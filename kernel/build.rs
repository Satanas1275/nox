use std::process::Command;
use std::env;
use std::path::PathBuf;

fn main() {
    let out_dir = PathBuf::from(env::var("OUT_DIR").unwrap());
    let manifest_dir = PathBuf::from(env::var("CARGO_MANIFEST_DIR").unwrap());

    // Compile assembly entry point
    let asm_src = PathBuf::from("src/arch/aarch64/entry.S");
    let asm_obj = out_dir.join("entry.o");

    let mut as_cmd = Command::new("aarch64-linux-gnu-as");
    // feature `sm6225` => debug visuel sur le framebuffer du bootloader (pas d'UART QEMU)
    if env::var("CARGO_FEATURE_SM6225").is_ok() {
        as_cmd.args(&["--defsym", "SM6225=1"]);
    }
    let status = as_cmd
        .args(&["-o", asm_obj.to_str().unwrap(), asm_src.to_str().unwrap()])
        .status()
        .expect("Failed to run assembler");

    if !status.success() {
        panic!("Assembly compilation failed");
    }

    // Tell cargo to link the object file
    println!("cargo:rustc-link-arg={}", asm_obj.display());

    // Use custom linker script
    let linker_script = manifest_dir.join("linker.ld");
    println!("cargo:rustc-link-arg=-T{}", linker_script.display());

    println!("cargo:rerun-if-changed=src/arch/aarch64/entry.S");
    println!("cargo:rerun-if-changed=linker.ld");

    // build.sh builds init first for the QEMU EL0 integration test. Direct
    // kernel-only Cargo builds still work with an empty embedded image.
    let workspace = manifest_dir.parent().unwrap();
    let init_image = workspace.join("build-output/nox-init.elf");
    let embedded = out_dir.join("nox-init.elf");
    if init_image.exists() {
        std::fs::copy(&init_image, &embedded).expect("Failed to copy embedded init");
    } else {
        std::fs::write(&embedded, []).expect("Failed to create empty embedded init");
    }
    println!("cargo:rerun-if-changed={}", init_image.display());
}