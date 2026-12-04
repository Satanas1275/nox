# Nox

Nox is an experimental, from-scratch ARM64 kernel written in Rust for the
Xiaomi Topaz (SM6225 / Snapdragon 6225). It is not Linux, an Android kernel, or
a compatibility shim. Existing Linux device trees and drivers are used only as
hardware documentation.

## Current status

This is an early kernel, **not a complete operating system yet**.

### Verified

- Boot to Rust in QEMU `virt`, including the EL2-to-EL1 transition and BSS setup.
- PL011 UART output in QEMU.
- Physical heap allocation test in QEMU.
- Embedded freestanding Rust `nox-init` runs at EL0 in QEMU, with a separate user
  stack and working `write`/`yield` SVC calls.
- A 1080x2400 graphical home screen is rendered by EL0 userspace through the
  SM6225 framebuffer mapping and captured as a PNG in the QEMU graphics test.
- A synthetic touch down/up pair in the graphics test exercises the EL0 input
  syscall and updates the on-screen tap counter; the capture checks this redraw.
- ABL accepts the generated Android boot image through `fastboot boot`.
- An earlier hardware build displayed the eight early-boot framebuffer squares.
- The relocated framebuffer-console image boots on the connected Topaz.
- The physical FocalTech chip-ID probe succeeds; actual coordinates and taps are
  not yet validated.

The physical microSD/ext4/EL0 chain still needs hardware validation on Topaz.
The SDHCI driver now configures external GPIO88 card detect and SDCC2 clocks,
preserves ABL's dedicated SD pins, and prints bounded hardware diagnostics. Only the embedded
QEMU userspace chain and synthetic touchscreen input are verified end to end.

### Implemented, at varying stages

- Allocation-free framebuffer text console using ABL's simple-framebuffer.
- Page-granular physical buddy heap reserved by the linker.
- Polling SDHCI single-sector PIO reads for `mmc@4784000`.
- Read-only ext4 loader: MBR partition discovery, 32/64-bit group descriptors,
  extents, direct and indirect blocks.
- ELF64/AArch64 parser and physical segment loading.
- Bounded FocalTech FT5452 polling over GENI I2C SE2, including GCC clock votes,
  TLMM reset/AVDD setup, chip-ID probing, and ten-slot report parsing. The chip-ID
  probe works on Topaz; coordinate polling still depends on ABL-loaded GENI firmware.
- Initial MMU setup with EL1-only kernel identity mappings, 4 KiB user mappings,
  a 32 KiB user stack, EL0 entry, and `write`/`exit`/`yield` SVC handling.
- Kernel and init use Rust's `aarch64-unknown-none-softfloat` target. The build
  rejects NEON vector instructions until exception frames preserve FP/SIMD state;
  this also prevents release-only vectorized stores during early heap setup.
- Skeletons for scheduling, VFS, GICv3, timers, and other drivers.

The early SD driver configures pinmux and GCC clocks but currently relies on
bootloader-configured regulators. Multiple processes, preemptive scheduling, and
a full application environment are not implemented yet. Touch coordinates, the
current SD/EL0 chain, and the EL0 graphical UI remain unverified on Topaz.

## Project structure

```text
nox/
├── kernel/              # no_std Rust kernel
│   └── src/arch/aarch64 # Entry, exceptions, MMU and device drivers
├── userspace/
│   ├── init/            # Freestanding Rust PID 1 with SVC wrappers
│   ├── shell/           # Planned shell
│   └── ui/              # Planned graphical UI
├── xtask/               # Build-tool experiments
├── tools/               # Reproducible development and capture tools
├── build.sh             # Reproducible QEMU/Topaz build
├── mkboot_ref.py        # Reference-header Android v4 image packer
└── build-output/        # Generated artifacts (gitignored)
```

## Regression checks

Run all host and QEMU checks without accessing a physical phone:

```bash
./tools/check.sh
```

This runs the FocalTech decoder tests, builds and boots the QEMU kernel through
EL0, verifies its SVC messages, creates the production Topaz image, and checks
the graphical home screen after a synthetic touch down/up cycle.

## Prerequisites

- Rust nightly with the `rust-src` component
- `aarch64-linux-gnu-as`, `aarch64-linux-gnu-ld`, and `aarch64-linux-gnu-objcopy`
- QEMU for development testing
- Python 3, gzip, and fastboot for Topaz images

## Build

### QEMU

```bash
./build.sh qemu_virt debug
qemu-system-aarch64 \
  -machine virt,virtualization=on -cpu cortex-a72 -m 1G \
  -nographic -kernel build-output/nox-kernel-qemu.elf
```

A successful minimal boot ends with:

```text
RUST: physical heap allocation OK
Kernel initialized successfully (minimal mode)
RUST: entering embedded init at EL0
NOX-INIT: Rust userspace running in EL0
NOX-INIT: SVC write and yield are operational
```

### SM6225 graphics test in QEMU

This developer-only target skips the unavailable SDHCI controller and starts the
embedded init with the production SM6225 framebuffer mapping:

```bash
./build.sh sm6225_gfxtest debug
python3 tools/capture_gfxtest.py
```

The capture is written to `build-output/nox-home.png`. It injects one synthetic
contact and release through syscall 5, then checks both the home-screen pixels
and the resulting tap-counter redraw. It does not emulate or validate GENI I2C,
the physical touchscreen, the Topaz panel, or microSD boot.

### FocalTech protocol tests

The report decoder is architecture-independent and can be tested on the host:

```bash
rustc --edition=2024 --test kernel/src/input/focaltech.rs \
  -o build-output/nox-focaltech-tests
build-output/nox-focaltech-tests
```

The tests cover idle/release frames, stale and unused slots, a second active
contact, the coordinate origin, fractional coordinate bits, and panel clamping.

### Xiaomi Topaz

The generic `mkbootimg` output was rejected by this device's ABL. `build.sh`
therefore uses `mkboot_ref.py` to retain a known-good v4 reference header while
replacing the kernel payload and size. By default it expects:

```text
../u-boot/topaz-u-boot.img
```

Set `BOOT_REF` to use another working Topaz v4 image:

```bash
BOOT_REF=/path/to/reference.img ./build.sh sm6225 debug
fastboot boot build-output/nox-boot.img
```

`fastboot boot` does not flash the phone. Prefer it while the kernel is highly
experimental. Add `release` instead of `debug` for an optimized build. Physical
Topaz images are linked at `0x70080000`, the address where this ABL places the
payload; Rust vtables and other absolute pointers require that exact base.

## microSD root filesystem

The intended layout is a small FAT32 boot partition and a Linux-type ext4 root
partition. The kernel discovers the first MBR partition of type `0x83`, mounts
it read-only, and attempts to load `/sbin/init`.

See [SDCARD-BOOT.md](SDCARD-BOOT.md) for the current layout, driver limits, and
installation instructions. The QEMU build embeds the same `nox-init` binary so
that EL0 execution can be tested without an SD card.

## License

MIT. See [LICENSE](LICENSE).
