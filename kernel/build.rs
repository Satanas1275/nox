use std::process::Command;
use std::env;
use std::path::PathBuf;

fn main() {
    let target = env::var("TARGET").unwrap();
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
}