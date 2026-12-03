# Nox Kernel

Custom ARM64 kernel written from scratch in Rust for Xiaomi Topaz (SM6225/Snapdragon 6225).

## Features

- Pure Rust `no_std` kernel
- ARM64/AArch64 architecture
- EL2→EL1 boot transition
- UART driver (PL011)
- Memory management (MMU, page tables)
- Scheduler (priority-based preemptive)
- VFS layer (ramfs, devfs, procfs, sysfs)
- Syscall interface (SVC)
- DTB parser
- GICv3 interrupt controller
- Generic timer

## Project Structure

```
nox/
├── kernel/          # Kernel source code
│   ├── src/
│   │   ├── arch/aarch64/  # ARM64 specific code
│   │   ├── drivers/       # Device drivers
│   │   ├── fs/            # Filesystem
│   │   ├── mm/            # Memory management
│   │   └── ...
│   └── linker.ld    # Linker script
├── userspace/       # Userspace programs
│   ├── init/        # PID 1
│   ├── shell/       # Shell
│   └── ui/          # UI
├── xtask/           # Build tool
├── build-output/    # Build artifacts (gitignored)
├── build.sh         # Build script
└── .cargo/          # Cargo config

```

## Building

### Prerequisites

```bash
# Rust toolchain (nightly)
rustup install nightly
rustup target add aarch64-unknown-none

# ARM64 cross-compiler
sudo apt install gcc-aarch64-linux-gnu

# Android tools
sudo apt install android-tools-mkbootimg fastboot
```

### Build for QEMU (development)

```bash
./build.sh qemu_virt debug
```

### Build for SM6225 (Xiaomi Topaz)

```bash
./build.sh sm6225 debug
```

Output: `build-output/nox-boot.img`

## Running

### QEMU

```bash
qemu-system-aarch64 \
  -machine virt,virtualization=on \
  -cpu cortex-a72 \
  -m 1G \
  -nographic \
  -kernel target/aarch64-unknown-none/debug/nox-kernel
```

### Real Hardware (Xiaomi Topaz)

**⚠️ WARNING: Experimental! May brick your device!**

```bash
# Boot without flashing (safe test)
fastboot boot build-output/nox-boot.img

# Or flash to boot partition (dangerous!)
fastboot flash boot build-output/nox-boot.img
```

## Current Status

- ✅ Kernel boots in QEMU virt
- ✅ UART output works
- ✅ Rust code executes
- ✅ BSS zeroing
- ✅ Stack setup
- ✅ ARM64 header for fastboot
- ⏳ EL2→EL1 transition (in progress)
- ⏳ MMU initialization
- ⏳ Display driver
- ⏳ Touchscreen driver

## Development

The kernel is in early development. Currently it boots and prints to UART, but doesn't have display or input drivers yet.

Next steps:
1. Complete EL2→EL1 transition
2. Initialize MMU and GIC
3. Parse DTB for hardware info
4. Initialize display framebuffer
5. Add touchscreen support
6. Launch userspace UI

## License

MIT OR Apache-2.0
