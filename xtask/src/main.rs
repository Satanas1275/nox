//! Nox Kernel Build Tool
//!
//! Usage: cargo xtask [build|run|test|clean|image]

use anyhow::{Context, Result};
use clap::{Parser, Subcommand};
use std::path::{Path, PathBuf};
use std::process::Command;

#[derive(Parser)]
#[command(name = "nox-xtask", version, about = "Nox kernel build tool")]
struct Cli {
    #[command(subcommand)]
    command: Commands,
}

#[derive(Subcommand)]
enum Commands {
    /// Build kernel for target
    Build {
        /// Target: qemu_virt (default) or sm6225
        #[arg(long, default_value = "qemu_virt")]
        target: String,

        /// Build profile: debug or release
        #[arg(long, default_value = "debug")]
        profile: String,

        /// Number of parallel jobs
        #[arg(short, long)]
        jobs: Option<usize>,
    },

    /// Run kernel in QEMU
    Run {
        /// Target: qemu_virt (default) or sm6225
        #[arg(long, default_value = "qemu_virt")]
        target: String,

        /// Build profile
        #[arg(long, default_value = "debug")]
        profile: String,

        /// Extra QEMU arguments
        #[arg(long)]
        qemu_args: Vec<String>,
    },

    /// Create boot image for fastboot
    Image {
        /// Target device
        #[arg(long, default_value = "sm6225")]
        target: String,

        /// Output image path
        #[arg(long, default_value = "target/nox-boot.img")]
        output: PathBuf,

        /// Kernel config
        #[arg(long)]
        config: Option<PathBuf>,
    },

    /// Clean build artifacts
    Clean {
        /// Target to clean
        #[arg(long)]
        target: Option<String>,
    },

    /// Run tests
    Test {
        /// Target
        #[arg(long, default_value = "qemu_virt")]
        target: String,
    },

    /// Show kernel size info
    Size {
        /// Target
        #[arg(long, default_value = "qemu_virt")]
        target: String,
    },
}

fn main() -> Result<()> {
    let cli = Cli::parse();

    match cli.command {
        Commands::Build { target, profile, jobs } => build(target, profile, jobs),
        Commands::Run { target, profile, qemu_args } => run(target, profile, qemu_args),
        Commands::Image { target, output, config } => image(target, output, config),
        Commands::Clean { target } => clean(target),
        Commands::Test { target } => test(target),
        Commands::Size { target } => size(target),
    }
}

fn build(target: String, profile: String, jobs: Option<usize>) -> Result<()> {
    let mut args = vec!["build", "--package", "nox-kernel"];

    match target.as_str() {
        "qemu_virt" => {
            args.extend(["--target", "aarch64-unknown-none-softfloat"]);
            args.extend(["--features", "qemu_virt"]);
        }
        "sm6225" => {
            args.extend(["--target", "aarch64-unknown-none-softfloat"]);
            args.extend(["--features", "sm6225"]);
        }
        _ => anyhow::bail!("Unknown target: {}", target),
    }

    if profile == "release" {
        args.push("--release");
    }

    if let Some(j) = jobs {
        args.extend(["-j", &j.to_string()]);
    }

    run_cargo(&args)?;

    // Now link the final kernel binary with entry.o and linker script
    let target_dir = format!("target/aarch64-unknown-none-softfloat/{}", profile);
    let staticlib = format!("{}/libnox_kernel.a", target_dir);
    let linker_script = "kernel/linker.ld";
    let output = format!("{}/nox-kernel", target_dir);

    // Find entry.o by searching build directory
    let build_dir = PathBuf::from(&target_dir).join("build");
    let entry_obj_path = find_entry_obj(&build_dir)?;

    // Link final binary
    let status = Command::new("aarch64-linux-gnu-ld")
        .args([
            "-T", linker_script,
            "-o", &output,
            entry_obj_path.to_str().unwrap(),
            &staticlib,
        ])
        .status()
        .context("Failed to link kernel")?;

    if !status.success() {
        anyhow::bail!("Linking failed");
    }

    println!("Kernel linked: {}", output);
    Ok(())
}

fn find_entry_obj(build_dir: &Path) -> Result<PathBuf> {
    for entry in std::fs::read_dir(build_dir)? {
        let entry = entry?;
        let path = entry.path();
        if path.is_dir() && path.file_name().unwrap().to_string_lossy().starts_with("nox-kernel-") {
            let obj_path = path.join("out").join("entry.o");
            if obj_path.exists() {
                return Ok(obj_path);
            }
        }
    }
    anyhow::bail!("entry.o not found in {:?}", build_dir)
}

fn run(target: String, profile: String, qemu_args: Vec<String>) -> Result<()> {
    // Build first
    build(target.clone(), profile.clone(), None)?;

    // Find kernel binary
    let kernel_path = find_kernel(&target, &profile)?;

    // Run QEMU
    let mut qemu_cmd = Command::new("qemu-system-aarch64");

    match target.as_str() {
        "qemu_virt" => {
            qemu_cmd.args([
                "-machine", "virt",
                "-cpu", "cortex-a72",
                "-m", "1G",
                "-nographic",
                "-kernel", kernel_path.to_str().unwrap(),
                "-serial", "stdio",
            ]);
        }
        "sm6225" => {
            // For SM6225, we'd need a proper device tree and firmware
            anyhow::bail!("SM6225 QEMU not yet supported - use fastboot on real device");
        }
        _ => anyhow::bail!("Unknown target: {}", target),
    }

    qemu_cmd.args(qemu_args);

    println!("Running: {:?}", qemu_cmd);
    let status = qemu_cmd.status()?;
    std::process::exit(status.code().unwrap_or(1));
}

fn image(target: String, output: PathBuf, config: Option<PathBuf>) -> Result<()> {
    // Build kernel
    build(target.clone(), "release".to_string(), None)?;

    let kernel_path = find_kernel(&target, "release")?;

    // Create boot image (Android boot.img format)
    // For fastboot boot, we need: kernel + dtb + ramdisk + cmdline
    println!("Creating boot image: {}", output.display());

    // TODO: Implement boot.img creation with mkbootimg
    // For now, just copy kernel
    std::fs::copy(&kernel_path, &output)?;

    println!("Boot image created (kernel only, no dtb/ramdisk yet)");
    Ok(())
}

fn clean(target: Option<String>) -> Result<()> {
    let mut args = vec!["clean"];

    if let Some(t) = target {
        args.extend(["--target", &format!("aarch64-unknown-none-softfloat")]);
        // Cargo clean doesn't support target-specific clean easily
    }

    run_cargo(&args)
}

fn test(target: String) -> Result<()> {
    let mut args = vec!["test", "--package", "nox-kernel"];

    match target.as_str() {
        "qemu_virt" => args.extend(["--target", "aarch64-unknown-none-softfloat", "--features", "qemu_virt"]),
        "sm6225" => args.extend(["--target", "aarch64-unknown-none-softfloat", "--features", "sm6225"]),
        _ => anyhow::bail!("Unknown target: {}", target),
    }

    run_cargo(&args)
}

fn size(target: String) -> Result<()> {
    let kernel_path = find_kernel(&target, "release")?;

    let output = Command::new("aarch64-linux-gnu-size")
        .arg(&kernel_path)
        .output()?;

    println!("{}", String::from_utf8_lossy(&output.stdout));
    Ok(())
}

fn find_kernel(target: &str, profile: &str) -> Result<PathBuf> {
    let target_dir = if target == "qemu_virt" { "aarch64-unknown-none-softfloat" } else { "aarch64-unknown-none-softfloat" };
    let profile_dir = if profile == "release" { "release" } else { "debug" };

    let path = PathBuf::from("target")
        .join(target_dir)
        .join(profile_dir)
        .join("nox-kernel");

    if path.exists() {
        Ok(path)
    } else {
        anyhow::bail!("Kernel not found at {:?}. Run build first.", path);
    }
}

fn run_cargo(args: &[&str]) -> Result<()> {
    let mut cmd = Command::new("cargo");
    cmd.args(args);
    cmd.current_dir(project_root());

    println!("Running: cargo {}", args.join(" "));
    let status = cmd.status()?;

    if !status.success() {
        anyhow::bail!("Command failed with exit code: {:?}", status.code());
    }
    Ok(())
}

fn project_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("..")
}