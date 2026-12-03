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

    let status = Command::new("aarch64-linux-gnu-as")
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