# Nox

Nox is an experimental, from-scratch ARM64 kernel written in Rust for the
Xiaomi Topaz (SM6225 / Snapdragon 6225). It is not Linux, an Android kernel, or
a compatibility shim. Existing Linux device trees and drivers are used only as
hardware documentation.

## Current status

See [Topaz hardware inventory](TOPAZ-INVENTORY.md) for the standalone SMEM and TSENS probe, Linux QRTR reference tool and offline sensor decoders.

This is an early kernel, **not a complete operating system yet**.

### Verified

- Boot to Rust in QEMU `virt`, including the EL2-to-EL1 transition and BSS setup.
- PL011 UART output in QEMU.
- Physical heap allocation test in QEMU.
- Embedded freestanding Rust `nox-init` runs at EL0 in QEMU, with a separate user
  stack and working `write`/`yield` SVC calls.
- A 1080x2400 graphical shell is rendered by EL0 userspace through the SM6225
  framebuffer mapping. Six status cards open detail pages, a Back control returns
  home, and vertical drags scroll the card list with bounded clipping.
- Synthetic drag and two-contact input in the graphics test exercises the EL0
  multitouch syscall, tracking IDs, persistent gesture trails, card activation,
  Back navigation, and scrolling. Complete home, detail, and scrolled frames are
  captured as PNGs.
- The phone accepts the generated Android boot image through `fastboot boot`.
  This command alone does not identify the bootloader implementation.
- An earlier hardware build displayed the eight early-boot framebuffer squares.
- The relocated framebuffer-console image boots on the connected Topaz.
- A guarded physical DPU test displayed a full-screen heap framebuffer outside
  ABL's reservation for five seconds, then visibly restored the ABL diagnostic
  screen. The SMMU remained read-only and the identity/bypass guards were
  enforced before the VIG0 source write.
- The user has confirmed physical microSD/ext4 loading of `/sbin/init`, the EL0
  graphical home screen, and working single-contact FocalTech touch on Topaz.
  The SDHCI driver configures GPIO88 card detect and SDCC2 clocks and preserves
  ABL's dedicated SD pins. These physical results are user-reported; automated
  checks use QEMU and synthetic input rather than the real Topaz devices.

### Implemented, at varying stages

- Allocation-free framebuffer text console using ABL's simple-framebuffer.
- Page-granular physical buddy heap reserved by the linker.
- Polling SDHCI single-sector PIO reads for `mmc@4784000`, with ARM64 physical-
  counter deadlines rather than optimization-dependent iteration timeouts.
  Failed commands reset the CMD and DAT circuits separately, following the
  read-only U-Boot/Linux references. Card identification makes at most three
  CMD0/CMD8 attempts and validates the CMD8 `0x1aa` response, bounding recovery
  from the intermittent physical timeout without retrying indefinitely.
- Read-only ext4 loader: MBR partition discovery, 32/64-bit group descriptors,
  extents, direct and indirect blocks.
- ELF64/AArch64 parser and physical segment loading, with checked header/table
  arithmetic, executable-header/version validation, W^X segment enforcement,
  alignment/congruence checks, rejection of segments sharing a permissions page,
  executable-entry validation, bounded file ranges, `filesz <= memsz`, and zeroed
  BSS tails.
- Bounded FocalTech FT5452 polling over GENI I2C SE2, including GCC clock votes,
  TLMM reset/AVDD setup, chip-ID probing, ten-slot report parsing, and tracking
  IDs. Physical single-contact polling and two simultaneous contacts with
  distinct tracking IDs are confirmed on Topaz. The driver depends on
  ABL-loaded GENI firmware.
- Initial MMU setup with EL1-only kernel identity mappings, 4 KiB user mappings,
  a 32 KiB user stack, EL0 entry, and `write`/`exit`/`yield` SVC handling.
  Image-bearing kernel blocks are split into 4 KiB pages: text/rodata is EL1 RX,
  data/heap/stacks/page tables are EL1 RW and privileged-execute-never. Other
  RAM and device blocks are also non-executable. The kernel checks representative
  text and heap descriptors before enabling the MMU with `SCTLR_EL1.WXN`; the
  linker emits separate RX/RW load segments and the build rejects W+X segments.
  Syscalls that access EL0 memory walk every referenced page, reject unmapped or
  insufficiently privileged ranges with `EFAULT`, and validate touch-buffer
  alignment and size before constructing a kernel slice. Init's runtime probes
  derive an actually unmapped page from the ELF BSS boundary and reject writable
  access to read-only text mappings, address overflows, and ranges crossing the
  end of the user window.
- By default, the shell draws directly into the mapped ABL framebuffer. It no
  longer reserves a panel-sized NOBITS fallback buffer in EL0 BSS, which keeps
  the early loader from consuming another 16 MiB buddy allocation. Direct ABL
  presentation is **not vsync-synchronized** and is not tear-free page flipping.
  An opt-in physical Topaz experiment can instead map a guarded heap back buffer
  and alternate the VIG0 source between it and ABL; see `NOX_DPU_FLIP=1` below.
  If flipping was active and a commit fails, the retained off-screen buffer is
  copied to ABL on subsequent presentations. The user has confirmed the flip
  path on Topaz with repeated shell navigation, scrolling, and touch interactions.
- Kernel and init use Rust's `aarch64-unknown-none-softfloat` target. The build
  rejects NEON vector instructions until exception frames preserve FP/SIMD state;
  this also prevents release-only vectorized stores during early heap setup.
- A read-only SM6225 DPU 6.10 inventory records the live MDSS/MDP revisions,
  VIG0/DMA0 source pipes, layer mixer, ping-pong and interface timing left by
  ABL. It deliberately performs no reset or MMIO writes; this is preparation
  for pipeline takeover, not active hardware acceleration. The physical probe is
  opt-in with `NOX_DPU_PROBE=1 ./build.sh sm6225 release` while its firmware
  compatibility is being checked. This diagnostic displays the complete snapshot
  and halts before touch/SD initialization so the values remain visible. Normal
  Topaz builds never read these registers.
- A separate `NOX_DPU_SHADOW_PROBE=1` diagnostic selects a pipe only when its
  address, 1080x2400 source/output geometry, 4320-byte stride and linear mode
  exactly match ABL's framebuffer. It rewrites the same source address and reads
  it back, without any CTL flush, format, clock, timing or reset write. Missing
  or ambiguous matches skip all MMIO writes. The physical VIG0 readback was
  `0x5c000000`, as expected. This tests shadow-register access, not hardware
  composition, DMA or page flipping.
- `NOX_DPU_COMMIT_PROBE=1` extends that diagnostic with one source-only flush.
  After a successful identical-address readback and only while `CTL_FLUSH` is
  completely idle, it writes VIG0's bit 0 (or DMA0's bit 11), waits 50 ms and
  checks that the flush cleared and the source address stayed unchanged. It
  never writes `CTL_START`, LM/CTL/INTF/DSC flush bits, a different address,
  geometry, format, clocks, timing or reset. On Topaz, the physical VIG0 flush
  bit changed from 1 to 0 after 50 ms and the source stayed at `0x5c000000`.
  This validates a minimal commit, not page flipping or accelerated rendering.
- `NOX_SMMU_PROBE=1` adds a read-only ARM SMMU v2 inventory for display streams
  `0x420` and `0x421`. It bounds the stream-group scan using ID registers and
  reads only context banks selected by matching translated streams. The physical
  probe found SID `0x420` in group 4, selecting context bank 3 with `SCTLR.M=0`
  and `TTBR0=0`; global faults were clear and the other display stream had no
  match. This is evidence for an identity/bypass path, not yet proof that a
  particular heap allocation is readable by the DPU. No SMMU register is written.
- `NOX_HEAP_FB_PROBE=1` combines the DPU and SMMU guards with a reversible
  five-second heap framebuffer experiment. It requires exactly one translated
  SID `0x420` mapping whose context has stage-1 translation disabled and stage-2
  bypass, no active SMMU fault, exactly the known ABL VIG0 geometry, and an idle
  flush register. Only then does it allocate 16 MiB, draw a deterministic
  1080x2400 stripe pattern, clean it to the point of coherency, change VIG0's
  source address and flush VIG0. It then restores `0x5c000000` through the same
  source-only path and rereads the SMMU. No SMMU, format, geometry, mixer,
  interface, clock, timing, reset or `CTL_START` write is present. The heap is
  deliberately retained while the diagnostic halts. On Topaz, the user visually
  confirmed the colored/black/white heap pattern for approximately five seconds,
  followed by the restored ABL diagnostic log with no reported error. This
  validates a temporary source switch and restoration, not accelerated rendering
  or tear-free page flipping; register readback alone was not treated as visual
  proof.
- `NOX_DPU_FLIP=1 ./build.sh sm6225 release` enables experimental double
  buffering for the physical shell. Initialization repeats the exact DPU/SMMU
  identity and geometry guards and reserves 16 MiB without writing the DPU. EL0
  receives a second 15 MiB framebuffer alias at `0x03000000` (ABL remains at
  `0x02000000`) through `SYS_FB_INFO`; it draws the complete off-screen buffer,
  cleans it for display DMA, and requests a source-only VIG0 flush. The kernel
  accepts only those two fixed aliases, never an arbitrary EL0 physical address,
  waits for the flush to finish and the interface frame counter to advance, then
  lets userspace exchange its front/back pointers. This removes the 10,368,000-
  byte full-frame copy; all pixels are still rendered by the CPU. If guards fail,
  the direct-ABL path is used. A failed commit disables further flips after a
  bounded restoration attempt; later frames are copied from the retained
  off-screen buffer into ABL. This build requires the new `/sbin/init` from the
  same build on microSD; an older init ignores the second alias and uses the copy
  fallback. On Topaz, this flip-enabled kernel was first booted with the previous
  microSD init, confirming the shell and touch through the copy fallback. After
  installing the flip-aware init, the user confirmed the Display page's flip
  status and successful repeated card/Back navigation, scrolling, and touch
  interactions through the actual double-buffered path. These are user-reported
  visual results rather than automated register captures. Tearing behavior and
  W^X have not been separately verified
  on this physical variant. It is not DPU composition, 2D acceleration, Adreno
  support, or a proven tear-free page-flip implementation. Physical multitouch
  was not separately reported by this validation. It cannot be combined
  with the halting `NOX_HEAP_FB_PROBE=1` diagnostic.
- `NOX_OVERLAY_PROBE=1 ./build.sh sm6225 release` builds a separate bounded,
  best-effort-reversible DMA0 composition diagnostic, now validated visually and
  by register readback on Topaz. In addition to the VIG0/SMMU guards, it requires an idle
  and inactive linear DMA0 with multirect disabled and the exact measured ABL
  clock, UBWC and CTL/LM0 state. The measured VIG0 route is stage 0, encoded as
  `2 << 0` in `CTL_LAYER0`; DMA0 is added at stage 1 with `3 << 18`. The
  allocation may not overlap any part of the ABL framebuffer.
  It reserves 512 KiB and draws a centered 320x320 opaque XRGB test tile. The
  only pipeline writes are DMA0 geometry/address/format registers, LM0 stage-1
  blend registers (`0x38`/`0x3c`), `CTL_LAYER0` routing, and one DMA0+LM0+CTL
  flush. VIG0's stage-0 blend registers are not changed. DPU 6.10 uses
  `setup_blendstage`, so `CTL_FETCH_PIPE_ACTIVE`, `CTL_PIPE_ACTIVE` and
  `CTL_LAYER_ACTIVE` are checked for their measured zero values but never
  written. The MDP clock registers contain force-on controls rather than clock
  status and likewise remain strictly read-only. Every changed register is read
  back before the flush; a successful frame advance permits a five-second
  visible window, followed by a bounded best-effort restoration attempt through
  the same checked path and a final SMMU fault inventory. Restoration is not
  guaranteed if the hardware stays busy or rejects a write. VIG0, clocks,
  timing, reset, SMMU and `CTL_START` are never written, and the allocation is
  retained while the diagnostic halts. On Topaz, the user visually confirmed the
  centered tile for five seconds and the subsequent return to the normal log.
  Apply readback reported DMA0 at `0x700b8000`, `CTL_LAYER0=0x010c0002`, stage-1
  blend `0x100`, and a completed `0x20840` flush. Restoration returned the DMA0
  address to zero, routing to `0x01000002`, and blend to `0x400`; both commits
  advanced frames and the SMMU fault state remained unchanged. These are separate
  user-reported visual and register-captured results for one temporary overlay,
  not shell integration, a general 2D accelerator, or an Adreno driver.
- `NOX_OVERLAY_FULLSCREEN=1 ./build.sh sm6225 release` selects a panel-sized
  variant of the same exclusive, halting and best-effort-reversible DMA0
  diagnostic. It reserves 16 MiB and fills a 1080x2400 premultiplied ARGB source
  with a 4352-byte stride (1088 allocated pixels per row, 1080 visible), because
  ABL's 4320-byte stride is not 64-byte aligned. The mostly transparent surface
  leaves the VIG0 console visible while a white panel-edge border and opaque,
  premultiplied 50%-alpha and clear central bands exercise geometry and blending
  for five seconds. It uses the same guards, `0x20840` flush and restoration path
  as the 320x320 probe. Host planning tests and the full host/QEMU suite pass.
  On 2026-12-07, a physical Topaz test visually confirmed the full-panel white
  border, opaque red, semi-transparent blue/green, fully transparent region and
  return to the VIG0 log. This is a user-reported visual result, not yet a shell
  integration or proof of tear-free updates.
- `NOX_DPU_OVERLAY=1 ./build.sh sm6225 release` enables the experimental shell
  cursor compositor and implies `NOX_DPU_FLIP`. The kernel reserves a fixed 16
  KiB, 64x64 ARGB surface, maps it read/write and non-executable at EL0 alias
  `0x04000000`, and reports it through `SYS_FB_INFO`. `SYS_CURSOR_PRESENT`
  accepts only that alias or zero to hide the plane, plus a bounds-checked packed
  top-left position; EL0 cannot supply a physical address. DMA0 uses linear
  ARGB8888 (`0x237ff`), premultiplied stage-1 blending (`0x600`) and the validated
  `0x20840` flush mask. The first visible request rechecks the live DPU state,
  accepting only ABL or Nox's managed flip buffer as VIG0's source. Subsequent
  moves write only `SSPP_OUT_XY` before the checked flush; release restores the
  captured inactive DMA0/LM0/routing state. A failed request disables the cursor
  after a bounded best-effort restoration and the shell redraws the primary
  contact in the CPU framebuffer. The shell and cursor pixels are still
  CPU-rendered, the other contacts and trail remain in VIG0, and VIG0/DMA0
  commits are separate rather than atomic or proven tear-free. The matching new
  `/sbin/init` is required on microSD. Host tests and QEMU debug/release checks
  pass. A physical Topaz test on 2026-12-07 confirmed cursor display, dragging,
  release/hide and continued shell interaction through `fastboot boot`. The first
  attempt hit the previously observed intermittent SDHCI CMD8 timeout; retrying
  the unchanged image booted successfully. Runtime CPU fallback and physical
  multipoint were not separately exercised by this test.
- `NOX_DPU_COMPOSITOR=1 ./build.sh sm6225 release` integrates the fullscreen
  DMA0 plane with the shell and implies `NOX_DPU_FLIP`. VIG0 retains the static
  base and is repainted only when the page, scroll, pressed card or counters
  change. Contacts and trails are rendered into a separate, transparent
  1080x2400 premultiplied ARGB surface with a 4352-byte stride. Two 16 MiB heap
  allocations are mapped read/write and non-executable at the fixed EL0 aliases
  `0x400000000` and `0x401000000`, above the kernel's 4 GiB identity map;
  `SYS_FB_INFO` reports mode 2 and
  `SYS_COMPOSITOR_PRESENT` accepts only these aliases or zero. Userspace clears
  and draws only the off-screen surface. The kernel cleans it for display DMA,
  performs the full guarded DMA0/LM0/CTL setup on the first presentation, then
  writes only `SSPP_SRC0_ADDR` on later presentations before the checked
  `0x20840` flush. Attempting to present the currently displayed alias returns
  `EBUSY`; invalid aliases return `EFAULT`. Errors disable the layer after a
  bounded best-effort restoration and trigger an immediate combined VIG0/copy
  redraw. No physical pointer, geometry or blend value is accepted from EL0.
  VIG0 and DMA0 commits remain separate, non-atomic and not proven tear-free;
  all pixels are still CPU-rendered and this is neither general 2D acceleration
  nor an Adreno/3D driver. The matching `/sbin/init` is required on microSD.
  Host tests, QEMU debug/release checks and legacy SM6225 builds pass. A build
  script bug discovered on 2026-12-07 discarded the `dpu_compositor` Cargo
  feature: every earlier image labeled as a compositor build actually contained
  the default kernel. Their successful physical boots therefore validated the
  default shell, touch/drag/release, two simultaneous contacts with distinct
  IDs, Display/Back navigation and scrolling, **not** the integrated VIG0+DMA0
  shell. The corrected v6 image reached `/sbin/init: out of memory` on its first
  physical run on 2026-12-08 and reached the shell after a retry. That retry did
  not establish whether every DPU allocation succeeded or a fallback was used.
  The cause was the init's 10,368,000-byte NOBITS fallback buffer: its ELF LOAD
  allocation rounded to 16 MiB, on top of 16 MiB for VIG0 and 32 MiB for DMA0,
  before the text, stack and loader allocations. The fallback now renders
  directly into ABL when no flip exists; the large static buffer is gone, empty
  ELF data segments are accepted, partial DMA0 reservations are released on
  errors, and boot logs report heap headroom. A build-time ELF budget check
  prevents this regression. Compositor v7 booted to its shell on physical
  hardware, but touch stopped responding. Its fullscreen EL0 aliases at 64 and
  80 MiB replaced identity mappings used by the kernel: the first 15 MiB window
  covered both SDHCI at `0x04784000` and the touch GENI SE2 at `0x04a88000`.
  Enabling the EL0 MMU therefore disconnected those devices. Compositor v8 keeps
  the old small-cursor alias unchanged, moves only the two fullscreen surfaces
  above 4 GiB, and creates their additional L1 page-table entry without touching
  any device mapping. A regression test covers the old collisions and the new
  disjoint ranges. The matching kernel and init are required. V8 is archived as
  `build-output/nox-boot-compositor-build-v8.img` (SHA-256
  `bcbb3a36f3074b2afa69f4ca99e1734b5dad8e40c8f709f777d21743ae067380`) with
  `build-output/nox-init-compositor-build-v8.elf` (SHA-256
  `6b2949f2bf56744eaa21fdc95b55a9f5c397396055285f70979e8e7b5b5a36c6`).
  The verified `build-output/sdcard-v8-touchfix/` staging tree contains that init
  and the unchanged reference firmware files. On 2026-12-08 the owner confirmed
  that v8 boots with correct display and working touch/navigation after the new
  init was installed on microSD. This validates the mapping fix and shell
  interaction; it is not a separate DMA0 register capture. Runtime DMA0-error
  fallback and actual CMD8 recovery remain unproven on hardware.
- `NOX_GPUCC_PROBE=1 ./build.sh sm6225 release` builds an independent, strictly
  read-only GPU clock-controller inventory. It reads 35 explicitly listed,
  aligned registers: 26 inside GPUCC `0x05990000..0x05999000` and nine inside
  GCC `0x01400000..0x015f0000`. GPUCC contributes both PLL mode/user/opmode/
  status groups, the GFX3D and GMU RCGs, ten branch/vote registers, and the CX/GX
  power-domain controls and status. GCC adds GPLL0, its main and GPU output
  votes, BIMC_GPU_AXI, MEMNOC_GFX and SNOC_DVM_GFX. It never reads or writes the
  Adreno GPU, GMU wrapper or Adreno SMMU, and it halts before DPU-write setup,
  touch and microSD. CX power is decoded from `GDS_HW_CTRL` at `0x1540`, GX from
  its GDSCR at `0x100c`; unsupported branch halt bits are reported as unknown.
  The decoder identifies RCG parents and divider ratios but deliberately does
  not infer frequencies without PLL/post-divider and external-parent evidence.
  Twenty-one host tests cover the register bounds, exact layouts, parent maps,
  conservative status decoding, votes, divider arithmetic, initial RCG planning
  and the physical
  GPLL0 fixture. The GCC-extended v2 image completed its first physical run on
  2026-12-08: all 35 bounded reads succeeded. GFX3D/GMU selected XO with their
  roots off, the measured CX/GX branches were off, CX and GX were powered down,
  and no clock or domain changed. Its raw GPLL0 values were valid but v2 read
  ACTIVE/LOCK_DET from the wrong register; Lucid/Trion reports both in `MODE`.
  The corrected v3 image also completed its physical run on 2026-12-08. GPLL0
  reported `MODE=0xd0118005`, active=true, lock=true, output=false and vote=true.
  GPUCC PLL0/PLL1 and both RCG roots remained off, CX/GX remained powered down,
  and the MEMNOC vote was set while its clock-off bit remained set. No clock or
  domain changed; a vote alone is not treated as a usable GPU memory path.
  Reviewing the two GPUCC PLL types then found the same latent source-register
  bug in their decoder: PLL0 is Zonda and PLL1 is Lucid, and both report
  ACTIVE/LOCK_DET in `MODE`. The physical all-zero GPU PLL readings are unaffected.
  Decoder-only v4 is archived as `build-output/nox-boot-gpuclocks-readonly-v4.img`
  (SHA-256 `b12f93582e0c4eaa709851876e31762795a4debe711c60ca275b7e4ca31eb849`)
  and awaits its first physical run. Earlier v3/v2/v1 images remain separate.
  A pure planner also models the lowest Linux RCG table entries:
  GFX3D `CFG=0x100` from proven 320 MHz PLL0_OUT_MAIN and GMU `CFG=0x505` from
  proven 600 MHz GPLL0_OUT_MAIN. A separate read-only MeowOS Topaz alternative
  models GFX3D at 300 MHz with `CFG=0x503` (GPLL0/2), avoiding GPU PLL0; it is
  not presented as a Linux frequency-table entry or a physical Nox measurement.
  Every program requires an idle, parked root and inserts bounded update/root-running waits. It never enables a PLL, branch, GDSC, GPU,
  GMU or SMMU; the 320/600 MHz inputs are reference requirements, not measured
  Nox frequencies. Five additional pure power-planning tests cover a separate
  CX-then-GX cold-start description. It accepts only the collapsed/clamped/off
  state measured by v3, pulses GX reset, releases its clamp and polls CX
  `GDS_HW_CTRL` versus GX `GDSCR` with bounded waits. Partially transitioned or
  already-powered states are rejected rather than implicitly power-cycled. Its
  operation type cannot name a GPU, GMU, SMMU or SCM access. The plan remains
  free of MMIO; its separate opt-in executor is described below. The read-only
  inventory is not an Adreno driver, clock enablement, power-domain control,
  firmware loading or hardware rendering.
- `NOX_GPU_POWER_PROBE=1 ./build.sh sm6225 release` builds the first mutable
  Adreno power diagnostic. It executes only the audited cold CX/GX plan in
  GPUCC: five read-modify-write operations, two bounded polls of at most 2,000
  reads with 1 µs spacing, and the prescribed short delays. It rejects any state
  other than the measured collapsed/clamped/off starting point. It changes no
  bus, PLL, RCG or branch and accesses no Adreno GPU, GMU, Adreno SMMU or SCM
  register/command. It halts before DPU writes, touch and microSD, and performs
  no implicit power-off or retry after an error. Success would establish only
  that CX/GX reached their expected power state, not that the GPU is operational.
  The full host/QEMU regression suite and release build pass. Archived artifacts
  are `build-output/nox-boot-gpupower-cold-v1.img` (SHA-256
  `e62078c0c5679df82e58b731ff8571b363f533ea595093b34eaacc90ec1de5b0`) and
  `build-output/nox-kernel-gpupower-cold-v1.elf` (SHA-256
  `d73b765b65558a338be4e66b6518cd0345d8270bef56e0d88e3b60a74cc124e0`).
  Its physical `fastboot boot` run on 2026-12-08 succeeded: the cold-state guard
  accepted the initial state, CX/GX reached power-on, GX clamp was released,
  GX reset read `0 -> 0`, and the CX/GX polls completed in 1/2 reads. Final raw
  values were CX GDSCR/status `0xf8222000/0x80001fe0`, GX GDSCR `0xf8222000`
  and clamp zero. This validates only CX/GX power-up; no clock, firmware or
  rendering functionality is implied.
- `NOX_GPU_BUS_PROBE=1 ./build.sh sm6225 release` builds a separate GCC-only
  diagnostic. It sets the GPLL0-to-GPUCC main source vote, then enables
  BIMC_GPU_AXI, MEMNOC_GFX and SNOC_DVM_GFX. Four masked writes preserve all
  other bits. GPLL0 MODE/OPMODE are never written: the source is a votable
  branch, so global output/run bits are not changed to enable it. GPLL0 source
  and BIMC use 10 µs delayed-enable semantics; only MEMNOC and SNOC have
  clock-off polls, each bounded to 200 reads at 1 µs intervals. The plan refuses
  to write unless GPLL0 is active, locked and has its main vote. BIMC request
  readback is not misreported as a halt-bit verdict. This image changes no
  GPUCC, CX/GX, RCG, GPU, GMU, SMMU or SCM state, has no implicit rollback, and
  halts before CX/GX power-up, DPU, touch and microSD. Eleven GCC host tests
  cover the decoders and bus plan. Archived artifacts are
  `build-output/nox-boot-gpubus-gcc-v1.img` (SHA-256
  `d1058c5e6fe7ac90a9268e6979d6fcd845a6a6c8eaa62c9fd9a728208fd0b8e3`) and
  `build-output/nox-kernel-gpubus-gcc-v1.elf` (SHA-256
  `285078b203e199291b34237a363cffbc42162d580a7d66ebc3de86b8770083a7`).
  Its physical `fastboot boot` run on 2026-12-08 stopped at MEMNOC_GFX offset
  `0x3600c`: after all 200 polls, the observed value was still `0x80004221`.
  The vote/request bit was already set, but clock-off bit 31 remained set and
  the RMW produced no visible change. The GPLL0 source-vote and BIMC writes had
  already executed; SNOC was not enabled and no GPUCC or Adreno step followed.
  No rollback was attempted. This is a failed prerequisite, not evidence of a
  working memory bus, and subsequent RCG, firmware, SMMU or PM4 work must not
  assume the MEMNOC path is active.
- `NOX_RPM_PROBE=1 ./build.sh sm6225 release` builds a strictly read-only
  inventory of the RPM SMD/GLINK transport needed for future VDDCX and gfx-mem
  requests. SM6225 uses SMD RPM here, not an RPMh BCM voter. The probe reads the
  `grt0` TOC at the end of message RAM `0x045f0000..0x045f7000`, validates at
  most 20 entries, then reads only the validated `ap2r` and `r2ap` FIFO headers.
  It performs at most 66 aligned word reads and reports whether both FIFOs are
  completely untouched. It sends no GLINK version/open command, writes no FIFO,
  requests no resource and does not kick the APCS doorbell. A used FIFO is an
  explicit reason not to attempt a second handshake: the read-only MeowOS
  reference records a RPM/SoC crash after such a rehandshake. Untouched FIFOs
  are a prerequisite report, not proof that a later handshake will succeed.
  Eight host tests cover bounds, exact read counts, malformed/duplicate/missing
  FIFOs and used-header detection. Archived artifacts are
  `build-output/nox-boot-rpm-readonly-v1.img` (SHA-256
  `44ddf2f326b1d3a5dd237a75d9fecc44512e19a840182e9f25c4f349fafb0b6b`) and
  `build-output/nox-kernel-rpm-readonly-v1.elf` (SHA-256
  `e72ef8ecfc0a54511644b6b2365674a8177fa7ee85418ccbcdf4a69ea6d77ad3`).
  Its physical run on 2026-12-09 decoded 10 TOC entries, AP2R at `0x200` and
  R2AP at `0x900`, both with data size `0x6f8`; all four head/tail words were
  zero. The kernel's `BOTH FIFOS UNTOUCHED=TRUE` verdict requires those four
  zeroes and resolves contradictory OCR digits in the phone-photo transcription.
  No handshake or write followed. A separate pure resource plan now
  records the exact DT mapping without sending requests: `sm6225.dtsi` includes
  `qcom,sm6115.h` and selects `qcom,sm6115-bimc`, so gfx-mem is BIMC node 4 to
  EBI node 6. The GPU-virtual IDs 0/165/266 do not apply. The EBI RPM slave
  resource is `slv` id 0; the BIMC clock is `clk2` id 0. The 320 MHz OPP requires
  VDDCX `rwcx` id 0 at low-SVS level 64 and contributes 1,068,359 kHz to the
  provider-wide BIMC maximum in each context. That contribution must be combined
  with other clients, not written as an autonomous global vote. Sixteen host tests
  cover the descriptors, conversions, clamping, overflow, exact 40/44-byte RPM
  request words and strict response decoding. The response decoder accepts a
  matching `msg#` acknowledgement only after checking all lengths and records;
  absent, duplicate or mismatched IDs, RPM `err` records and unknown types fail.
  Serialization performs no transport operation. A separate
  pure GLINK handshake plan supplies the control state machine. Its
  constructor rejects any nonzero AP2R/R2AP head or tail before producing the
  initial VERSION(1) action. It encodes OPEN(lcid=1, "rpm_requests"), accepts
  either arrival order for the remote OPEN and local OPEN_ACK, and emits the
  remote-channel OPEN_ACK. An identical duplicate VERSION_ACK while opening is a
  no-op. Repeated valid RPM OPEN events are acknowledged and the latest RPM RCID
  is kept for this control-only report; the single-request executor refuses an
  ambiguous channel after repeated RPM OPEN events instead of guessing an RCID.
  A well-formed OPEN for another service is consumed
  without an ACK or RPM-state change. Unsupported versions/features, wrong local
  channel IDs, data frames and unexpected commands fail terminally. Nox never
  purges an unknown command. The plan itself contains no FIFO/MMIO write, APCS doorbell,
  timeout loop or RPM resource request. Fifteen host tests cover its exact wire
  words, bounded frame sizing/decoding, untouched-FIFO gate, repeated OPEN and
  both opening orders.
  A separate pure transport plan computes wrapped TX/RX availability, reserves
  aligned writes with one free slot, describes two-segment copies and validates
  complete RX consumption. It encodes single-fragment TX_DATA on local channel 1
  with intent zero: 40/44-byte RPM chunks occupy exactly 56/64 FIFO bytes. RX
  decoding checks the remote channel ID, rejects continuations, fragmentation,
  bad lengths and chunks over 256 bytes, and excludes alignment padding. Twelve
  host tests cover ring wrap-around, capacity guards and exact TX_DATA layouts.
  This module likewise performs no FIFO read/write, head/tail update or doorbell.
  A pure pipeline composer now connects these stages: request preparation fails
  before both opening conditions are complete, retains the negotiated remote ID,
  and validates a pending transaction during response validation. Only a complete
  unfragmented frame on that channel with a matching, error-free `msg#` yields a
  completion and its aligned RX consumption length. Wrong channels/IDs, RPM
  errors and fragments return no completion and no permission to advance RX.
  Seven integration tests cover the combined path; their host harness runs 49
  tests including the underlying module suites. The handshake-only image below
  does not invoke this resource-transaction pipeline.
- `NOX_RPM_HANDSHAKE_PROBE=1 ./build.sh sm6225 release` builds a separate,
  exclusive GLINK control-only diagnostic. It repeats the bounded inventory on
  every boot, requires all four FIFO counters to be zero, and reads them again
  immediately before the first write. It sends VERSION(1), negotiates VERSION or
  VERSION_ACK, opens `rpm_requests` on LCID 1, acknowledges the remote channel,
  and stops after both open conditions hold. Two independent 1000-poll budgets
  bound version and opening waits. AP2R copies use validated two-segment wrap
  handling, `dsb sy`, head publication, then only APCS mailbox bit 0 at physical
  `0x0f111008` (global base `0x0f111000`, IPC offset 8). R2AP tail advances only
  after a valid event and every required response succeed. Unknown, malformed,
  fragmented or data frames are not purged; errors and timeouts have no retry.
  This image contains no executor call for TX_DATA, VDDCX/EBI/BIMC requests, RCG,
  SMMU, zap or PM4, and halts before DPU, touch and microSD. Twenty-four session,
  single-request and fixed-sequence execution tests cover both opening orders, a duplicate VERSION_ACK
  after OPEN without new TX, an unrelated GLINK_SSR OPEN without ACK and with the
  RPM RCID retained, TX/RX wrap, initial used-FIFO rejection, unknown and truncated
  frames, failed-response preservation, strict one-request acknowledgement/error
  handling, no-retry timeout, ambiguous-RCID rejection, exact three-request ordering,
  both FIFO wraps, and stopping after a bad ACK at any sequence stage; their combined harness
  runs 77 tests after adding the seven-request bus-vote plan and its per-stage failure test. Archived
  v1 artifacts are
  `build-output/nox-boot-rpm-handshake-v1.img` (SHA-256
  `1daaaa8cf887e8d9de5d75a8e8f8fc508379138eb61f6217076eb66bf47dcaa7`) and
  `build-output/nox-kernel-rpm-handshake-v1.elf` (SHA-256
  `b9fc04bb5f50c841b5943deb3c58f970a625918773e13d31e6556149d1695b`).
  Its physical run on 2026-12-09 stopped with `HANDSHAKE(UnexpectedEvent)`;
  no retry, FIFO purge or resource vote followed. Diagnostic v2 kept the same
  state machine and enriched that error. Its physical run on 2026-12-11 reported
  `UnexpectedEvent { phase: AwaitOpen, event: VersionAck }`. Its artifacts are
  `build-output/nox-boot-rpm-handshake-diag-v2.img` (SHA-256
  `d7acd2e7fc7774a9a1268e0201add9c4d74dac291a6073fee17108fd6440da00`) and
  `build-output/nox-kernel-rpm-handshake-diag-v2.elf` (SHA-256
  `a529489adfdd83c782971ff12c4e118d07702356fee0d7fb0ce4b12546881122`).
  Diagnostic v3 accepts only an identical VERSION_ACK during AwaitOpen as a
  no-op, matching both reference implementations; mismatched negotiation remains
  terminal and no extra response is sent. Its artifacts are
  `build-output/nox-boot-rpm-handshake-diag-v3.img` (SHA-256
  `7539978294c6e3aa50d809cfe530b871ebf4c10b61a267a44d18655ac399e50c`) and
  `build-output/nox-kernel-rpm-handshake-diag-v3.elf` (SHA-256
  `580d4f9970b1d857e2166c9b9c37d1e67201d9b8e8166eabb9463090640af3db`).
  Its physical run on 2026-12-11 passed the duplicate VERSION_ACK and then
  stopped with `WrongChannel`, again without retry, purge or resource vote.
  Diagnostic v4 preserves every transition and separates `DuplicateOpen` with
  both channel IDs from `WrongChannel` with the received name and length. Its
  artifacts are `build-output/nox-boot-rpm-handshake-diag-v4.img` (SHA-256
  `d8c489f79e3b19301917e5419ad816584128dee67ed5c0c29d4b72a3308a1173`) and
  `build-output/nox-kernel-rpm-handshake-diag-v4.elf` (SHA-256
  `dcfdcc1c0884c282bca6c4164fb5a3fb2111a635b1ae68bd47c125fcbccb95c0`).
  Its physical run on 2026-12-11 identified `DuplicateOpen` for RCID 2 followed
  by RCID 3, but that error did not record the second channel name. Diagnostic
  v5 acknowledged repeated OPEN events only for the RPM name and rejected other
  services. Its physical run then identified RCID 3 as `GLINK_SSR`, name length
  10; no OPEN_ACK was sent for that service. Its artifacts are
  `build-output/nox-boot-rpm-handshake-diag-v5.img` (SHA-256
  `59b4b3650cdaaebf94ed29b36f4dd617674ce8938a679b38a1e8a826bfba707f`) and
  `build-output/nox-kernel-rpm-handshake-diag-v5.elf` (SHA-256
  `c655997ca6b350269252b0be0d9ed06799e6fff4478fe522284a504b56fa6b99`).
  Diagnostic v6 consumes a well-formed unrelated OPEN without an ACK or RPM-state
  change, preserving RPM RCID 2. Its artifacts are
  `build-output/nox-boot-rpm-handshake-diag-v6.img` (SHA-256
  `cfd549dc4e2a0bd7eb22640f5ef9c1927ff17e17fa9a5a57aa924a561727fb65`) and
  `build-output/nox-kernel-rpm-handshake-diag-v6.elf` (SHA-256
  `d3ee7355a2752031e8bd3b7587f06a64d40f889eefb66c63297d089cfb9950cc`).
  Its physical run on 2026-12-11 completed successfully: RPM RCID 2, LCID 1,
  version/open polls 2/5, four TX and five RX frames, final AP2R head `0x30` and
  R2AP tail `0x48`. The exact sequence was VERSION, a duplicate VERSION_ACK,
  RPM OPEN 2, GLINK_SSR OPEN 3 and local OPEN_ACK. No resource request, retry or
  FIFO purge followed, and the probe halted before DPU, touch and microSD.
- `NOX_RPM_VDDCX_ENABLE_PROBE=1 ./build.sh sm6225 release` builds a separate,
  exclusive one-request VDDCX enable probe. After the same validated handshake,
  it drains queued control frames and requires empty RX, a 1-ms wait, then empty
  RX again. Only one observed RPM remote OPEN authorizes active `rwcx[0] swen=1`
  once as `msg_id=1`: a 40-byte RPM packet in a 56-byte TX_DATA FIFO frame. This
  ordering follows the read-only Linux `rpmpd_power_on()` reference, which sends
  enable before any optional corner. The runner waits at most 1000 ms for one
  unfragmented response on the negotiated RCID and requires one exact error-free
  `msg#` acknowledgement. R2AP tail advances only after all channel, frame,
  length and message checks pass. Wrong RCID/message, RPM errors, fragments,
  truncation, timeout and repeated RPM OPEN stop without a second send or FIFO
  purge. A repeated OPEN racing later than the final pre-TX head read cannot be
  excluded atomically; it is rejected before RX consumption, with no retry. No
  LOW_SVS, EBI/BIMC, GPUCC, SMMU, zap or PM4 action follows either success or
  failure; the image halts before DPU, touch and microSD. The corrected v2
  artifacts are `build-output/nox-boot-rpm-vddcx-enable-v2.img` (SHA-256
  `dccde857e2949c10ee9449d6e8b03492a705a502bb14925416fd1f8fd6206959`) and
  `build-output/nox-kernel-rpm-vddcx-enable-v2.elf` (SHA-256
  `2a710da231ee86f9b749b56a1c094452341c2fb1239d5d7b2a714e9a4dfb2fa5`).
  Two release builds produced identical hashes. All host and QEMU checks passed.
  Its physical `fastboot boot` run on 2026-12-11 returned `[DONE]`: RCID 2,
  LCID 1, `msg#=1`, a 40-byte response FIFO frame, version/open/request polls
  2/5/2 and five TX/six RX frames. This proves one exact active-enable RPM
  acknowledgement, not GPU power, clocks or rendering. No further vote or GPU
  action followed. An OCR transcription of the final head/tail values was
  inconsistent with the deterministic host model and is not recorded as exact.
  The unbooted v1 artifacts lacked the queued-control drain and are superseded;
  do not test them.
- `NOX_RPM_VDDCX_LOW_SVS_PROBE=1 ./build.sh sm6225 release` builds a separate,
  exclusive fixed three-request probe on one fresh handshake. It sends active
  `rwcx[0] swen=1` as `msg_id=1`, active `rwcx[0] vlvl=64` as `msg_id=2`, then
  sleep `rwcx[0] vlvl=64` as `msg_id=3`. Every send repeats the queued-control
  drain, empty/1-ms/empty quiescence check and unique-RCID guard. Only the exact
  error-free ACK for the current message authorizes the next request. Any error
  reports its zero-based request index, message ID and number of completed ACKs,
  then prevents every later request, retry and FIFO purge. Cargo rejects enabling
  this feature together with the enable-only probe, even outside `build.sh`. No
  EBI/BIMC vote, GPUCC access, SMMU, zap or PM4 action exists in this path. The archived v2
  artifacts are `build-output/nox-boot-rpm-vddcx-low-svs-v2.img` (SHA-256
  `38f65fdf6f3105129e15231c8f5a838a49139ab455a5e23193c4e0900fe0c20e`) and
  `build-output/nox-kernel-rpm-vddcx-low-svs-v2.elf` (SHA-256
  `28975dfc838dad9ca7c0c84357ae40fae1bac55c7f7ef37f0bca763828af9221`).
  Two release builds produced identical hashes and all host/QEMU checks passed.
  Its physical `fastboot boot` run on 2026-12-12 returned `[DONE]`: RCID 2,
  LCID 1, exact 40-byte ACK FIFO frames for `msg#1/2/3`, two request polls for
  each stage, version/open polls 2/5, seven TX/eight RX frames, final AP2R head
  `0xd8` and R2AP tail `0xc0`. No further vote followed. This proves the three
  exact RPM acknowledgements, not MEMNOC, GPU clocks, firmware, SMMU, PM4 or
  rendering. The unbooted v1 lacked the Cargo-level feature-exclusion guard and
  is superseded; do not test it.
- `NOX_RPM_GPU_BUS_VOTE_PROBE=1 ./build.sh sm6225 release` builds a separate,
  exclusive seven-request lowest-OPP bus-vote probe. Messages 1–3 are the exact
  VDDCX sequence above. Messages 4/5 vote EBI `slv[0] bw=0` in active/sleep as
  U64: this is the average-only EBI path and the DT has no `opp-avg-kBps`, so it
  is not a claim that GPU peak bandwidth is zero. Messages 6/7 vote BIMC
  `clk2[0] KHz=1068359` in active/sleep as U32, matching `RPM_ALWAYS_TAG` at the
  lowest OPP. Nox currently has no other AP BIMC client, so this fixed value is
  its complete AP aggregate; adding another Nox client requires reaggregation.
  The shared const-generic executor retains the same drain, quiescence, unique
  RCID, single-send, exact-ACK and no-retry rules for all seven messages. A bad
  ACK at any of the seven stages prevents every later request; in particular an
  active-EBI failure prevents sleep-EBI and both BIMC votes. No MEMNOC, GPUCC,
  SMMU, zap or PM4 access exists in this image, which halts before DPU, touch
  and microSD. Cargo and `build.sh` reject it with the standalone VDDCX probes
  and other diagnostics. The 77-test RPM harness checks every encoded frame and
  predicts seven immediate-ACK TX sizes `[56,56,56,64,64,56,56]`, final AP2R
  head `0x1c8`, R2AP tail `0x160`, 11 TX/12 RX frames and 11 doorbells. These
  are host-model expectations, not physical measurements. The full host/QEMU
  suite passes. Two release builds produced identical artifacts:
  `build-output/nox-boot-rpm-gpu-bus-vote-v1.img` (SHA-256
  `ea406cf2804ec5b31a5be276eddda80999591246775a21a56c76af524a641263`) and
  `build-output/nox-kernel-rpm-gpu-bus-vote-v1.elf` (SHA-256
  `8646f01453da47c71bf9cfc0087c9c9f5a0a6f6899c7569fe418f7f6d876c6a0`).
  The Topaz log supplied on 2026-12-13 confirms seven exact ACKs, RCID 2,
  LCID 1, 40 FIFO bytes and two polls per reply, version/open polls 2/5,
  TX/RX 11/12 and final head/tail 0x1c8/0x160. Clock state remains unverified.
- `NOX_GPU_PATH=gcc ./build.sh sm6225 release` runs the same seven requests
  before the GCC bus plan. `NOX_GPU_PATH=power_gcc` adds guarded cold CX/GX
  power-up between the RPM and GCC stages. Compare separate ABL boots to
  isolate the effect of power on MEMNOC. Both check GPLL0 active, lock and
  main vote before writes and at final readback. The power variant takes a
  fresh GCC snapshot after power-up. A failed stage stops the sequence without
  rollback. Neither path programs RCGs, touches Adreno registers or renders.
  The host register model replays the physical MEMNOC timeout, tests masked
  writes on success and injects loss of PLL lock during SNOC enablement.
  On Topaz the GCC-only continuation after RPM timed out at 0x3600c with
  0x80004221 on the last poll. The subsequent snapshot showed 0x4221.
  With cold power between RPM and GCC, CX/GX took 1/2 polls, clamp was 0,
  GPLL0 MODE stayed 0xd0118005 and GPU votes changed 0xc05d5b to 0xc0dd5b.
  BIMC/MEMNOC/SNOC read 1/0x2221/1 with MEMNOC/SNOC polls 1/1.
- `NOX_GPU_PATH=gmu ./build.sh sm6225 release` continues the successful
  power_gcc sequence only after GCC verification. The SM6225 Lucid GPLL0
  L/alpha registers (GCC +0x4/+0x40) must contain 31/0x4000. With the
  Topaz 19.2 MHz reference this implies a nominal 600 MHz parent.
  The Linux gpucc-sm6225 GMU table selects source 5 divided by 3. Nox
  requires a parked root, an idle CX_GMU branch and powered domains,
  writes CFG 0x505, requests UPDATE, forces ROOT_EN and enables CX_GMU.
  Each wait allows 500 reads at 1 µs spacing. No retry or rollback.
  Success checks register state only. The GMU itself, GFX3D, firmware,
  SMMU and PM4 remain untouched. The test stops before normal boot.
  Archived `build-output/nox-boot-rpm-gmu-v1.img` SHA-256
  `209fe2783739f1d4b1131581a8db7595b7cf571ddc07c32269863505f126dfa9`.
  The physical Topaz run confirmed GPLL0 L/alpha 0x1f/0x4000. GMU
  CMD/CFG/CX changed from 0x80000000/0/0x80004220 to 2/0x505/0x4221.
  UPDATE, ROOT and CX_GMU each took one poll. This verifies the nominal
  200 MHz configuration. The SM6225 DT uses the GMU clock name even
  though this GPU has no independent GMU processor.
- `NOX_GPU_PATH=gfx3d ./build.sh sm6225 release` continues the GMU path.
  It requires the same stable parent and bus, powered CX/GX, a live GMU
  clock and a parked GFX3D root with no GX request. The experimental
  configuration 0x503 uses GPLL0 divided by two (nominal 300 MHz).
  Source 5 is in the SM6225 parent map. Linux's lowest listed rate uses
  GPU PLL0 at 320 MHz. This probe leaves GPU PLL0 and PLL1 untouched.
  The root executor checks UPDATE and ROOT_OFF with 500-read limits.
  AHB uses 10 µs delay and request readback, CXO checks clock-off with
  up to 500 reads and GX_GFX3D checks the request only (BRANCH_HALT_SKIP).
  No CX_GFX3D request, Adreno register access, firmware or rendering.
  Failure leaves partial state in place until reboot.
  Archived `build-output/nox-boot-rpm-gfx3d-v1.img` SHA-256
  `20166abbc23d8c45a2fda5ac43bcbfb57bc07833497d64700d83f99d14b352e1`.
  The physical Topaz run returned GFX CMD/CFG/GX 0x80000000/0/0x80004220
  then 2/0x503/0x4221. AHB and CXO stayed at 1. UPDATE, ROOT and CXO
  took one read each. The actual clock frequency remains unmeasured.
- `NOX_GPU_PATH=adreno ./build.sh sm6225 release` adds read-only core
  access after GFX3D success. The SM6225 DT gives a 0x40000-byte window
  at 0x05900000. A6xx XML indices are converted from dwords to bytes.
  The probe reads RBBM_STATUS and samples CP_ALWAYS_ON_COUNTER low twice
  with a 100 µs delay plus console overhead. Only forward progress allows
  reads of SQE control, ring control and both ring pointers. A static
  counter is inconclusive. No CP writes, firmware load, SMMU setup or PM4.
  A device read may stall or fault. The last RD line names the access.
  Archived `build-output/nox-boot-rpm-adreno-v1.img` SHA-256
  `c74b9e97f0e0d5cffeebc747e361f9782cb2d40a01c5861376c69ac5a833a8f1`.
  Physical Topaz result: RBBM_STATUS 1, CP counter 0x60d90 to 0x67185
  (+25589), SQE and ring controls zero, reported pointer values zero.
  The supplied log lists 0x5902010 for RPTR. The source and Linux A6xx
  XML use 0x5902018 (word 0x806). Recheck the address on the next boot.
  Counter progress alone does not establish command execution.
- `NOX_GPU_PATH=smmu ./build.sh sm6225 release` continues after a successful
  core sample. It checks GCC, CX and AHB, votes GPUCC HLOS1 at +0x5000
  with a single masked write if needed, then polls up to 200 times.
  The SMMU itself is read-only. Global ID0, ID1 and sCR0 constrain the
  SMR/S2CR scan within the 64 KiB DT window at 0x059a0000. The output
  counts all matching groups per SID, including duplicates. CLIENTPD and
  route type matter when interpreting those counts. No context writes,
  page tables, firmware or PM4. A stalled MMIO access can still hang.
  Archived `build-output/nox-boot-rpm-adreno-smmu-v1.img` SHA-256
  `9b38d1eddd00f329f3b26a827b20c345ec238cf9920baff175e9f6072ee55712`.
  On Topaz HLOS1 changed from 0 to 1 in one poll. ID0/ID1/sCR0 were
  0x4c017e04/0x20000005/0x00200406. Four groups, five context banks,
  legacy SMR validity and no matches for SIDs 0/1/2. CLIENTPD is clear
  and USFCFG is set, so unmatched streams fault. No DMA was attempted.
- `NOX_GPU_PATH=cb0 ./build.sh sm6225 release` prints all SMR/S2CR pairs
  and counts invalid entries separately from unmatched streams. Linux
  qcom_adreno_smmu_alloc_context_bank selects CB0 for the GPU. Only on
  the observed Topaz layout, with unchanged unmatched-stream policy,
  live clocks, no GPU matches and no valid translation targeting CB0,
  read ID2, GFSR, CBAR0, CBA2R0, SCTLR, TCR and FSR. ID1 places CB0 at
  page 8 (0x059a8000). No SMMU writes or table walks. An invalid SMR
  does not establish ownership. A read may stall. Archived image
  `build-output/nox-boot-rpm-adreno-cb0-v1.img` SHA-256
  `32d5c3e52e29d373bff1bf6d6c5b1652cc63c2af7b7462e8c46f7de94af4f4cb`.
  Physical Topaz result: four zero SMRs, no CB0 route, ID2 0x5511,
  CBAR0/CBA2R0 zero, SCTLR 0x2041650c, TCR 0x40000142, GFSR/FSR zero.
  RPTR word 0x806 and decimal byte offset 8216 agree with 0x5902018.
- `NOX_GPU_PATH=vm ./build.sh sm6225 release` adds an experimental,
  mutable stage-1 CB0 test after the inventory. It requires the measured
  layout, four zero SMRs, sCR0 0x00200406, disabled CB0, zero CBAR/CBA2R
  and no reported faults. A pinned 64 KiB heap block below 4 GiB contains
  three AArch64 tables, a result page and a 32 KiB ring. A 32-bit IOVA
  space maps only the ring at 0x40010000 (RO) and result at 0x40020000
  (RW), both XN. A four-word CP_MEM_WRITE is staged in RAM only.
  After cache cleaning, program CBA2R0/CBAR0, TCR2/TCR, TTBRs and MAIRs,
  invalidate ASID 1, sync with up to 500 polls and enable translation in
  the isolated bank. Verify register fields, faults and unchanged routing.
  No SMR/S2CR or GPU writes. ID0.ATOSNS is set, so no ATS1PR test is
  attempted. Readback cannot establish that the hardware walks the tables.
  The probe leaves its allocation and any partial changes until reboot.
  Archived `build-output/nox-boot-rpm-adreno-vm-v1.img` SHA-256
  `d893f4d0f2d3f9f4d7ffb87f7e29554fd3e0aa947d610d9a410747e68553c6a7`.
  On Topaz v1 stopped after MAIR, before TLBIASID, with GFSR=0,
  FSR=0x400 and SCTLR.M clear. It incorrectly classified FORMAT as a
  fault. ARM_SMMU_CB_FSR_FORMAT occupies bits 10:9. The corrected guard
  ignores only those bits, rejects unexpected bits and never clears FSR.
  Isolated v2 image `build-output/nox-boot-rpm-adreno-vm-v2.img` SHA-256
  `46a2f265638e6578b5454c55562853df71b3754bb9edac1b44744d10fc3996a6`.
- `NOX_GPU_PATH=route ./build.sh sm6225 release` adds a temporary SID0/1
  match after CB0 enablement, readback and table verification. Requires
  empty SMRs and the observed group 0 fault destination fields. Program
  S2CR0 for CB0 before publishing SMR0 0x80010000. Wait 100 µs and check
  state, then invalidate SMR0 and verify detachment before restoring S2CR0.
  If invalidation fails the destination remains CB0 until manual reboot.
  No SID2 assignment or CP submission. The test verifies register state
  only. CB0 and its allocation stay live until reboot. Archived image
  `build-output/nox-boot-rpm-adreno-route-v1.img` SHA-256
  `56517102cdd941bcdddbd0ba2d21cc510045e0dc5fa2aeacd3459de0772f9f5a`.
  The transcribed Topaz route-v1 log reported SCTLR=7 after a 0x1007
  write, GFSR=0 and FSR=0x400. The stop was before any routing write.
  Treat numeric photo transcriptions as provisional. For this single-ASID
  test, accept exactly 7 or 0x1007 at enable and routing checks. The only
  difference is ASIDPNE. Recheck TTBR0 including ASID after enable.
  The VM probe prints the decoded state. Route-only build
  `build-output/nox-boot-rpm-adreno-route-v2.img` SHA-256
  `0ffa48b9f29999eba379877798033b3de8ecb20cb9e3aa55649943da3bf1f801`.
- `NOX_GPU_PATH=sqe ./build.sh sm6225 release` adds SQE staging to
  the temporary route diagnostic. The build verifies the pinned SHA-256
  of a630_sqe.fw in the sibling tapas-mainline-project firmware tree.
  This optional image embeds that local firmware. The probe pins 128 KiB,
  removes the four-byte prefix and copies 32,500 bytes into eight zero-padded
  pages at GPU address 0x40030000, read-only and XN. It checks the table
  layout before activating CB0. No SQE start, ZAP load, CP submission or
  hardware walk is tested. Archived `build-output/nox-boot-rpm-adreno-sqe-v1.img`
  SHA-256 `9a0cbcada060015355a782eca134982ed5b64b29c793c10f13a530d8944bd3a9`.
  The transcribed SQE v1 run reached CB0 enablement, then reported
  Restore(2908160) or 0x002c6000 after trying to restore 0x002e60ff.
  The old error path discarded the result of the live match. A firmware
  that ignores FAULT writes, as described in Linux arm-smmu-qcom.c,
  could explain this. The device behavior needs separate confirmation.
  SQE v2 reports the live check, fault state and cleanup separately.
  It never requests BYPASS. A detached SMR with stale destination fields
  remains a warning, and a failed detach prevents any destination change.
- `NOX_GPU_PATH=preflight ./build.sh sm6225 release` adds a stopped-CP
  register test before SID publication. It validates pinned SQE, MDT and
  B02 inputs. The packed metadata and zero-padded external segment go
  into the CPU-only tail of the pinned allocation. No reserved ZAP memory
  access, secure calls or authentication. The ring holds 312 words for
  two markers and 16 rows of 16 pixels in the result page. This is a
  memory-write workload. No commands are submitted.
  With empty SMRs and cold CP registers, the probe writes SQE base, ring
  base and ring control, reads them back and attempts reverse restoration.
  An unexpected CP state, isolation loss or failed readback stops the test.
  It never writes CP_SQE_CNTL, RPTR or WPTR. A stalled MMIO access can
  prevent cleanup. Reboot after every probe.
  `./tools/build_adreno.sh` builds both phone images and checks their
  decompressed firmware contents. See SDCARD-BOOT.md for boot commands.
  `tools/adreno_preflight_tests.rs` exercises the register transaction,
  real local firmware where available, a software table walk and the PM4
  output model. These tests do not establish device-side memory access.
  Release image SHA-256 values for the first local builds are
  `cda0fca6b10156f81006dfe90e0f433de5643f5cffcee92073e31ffd5b40fdec`
  for SQE v2 and
  `464ca0c268fe3a6894365b5cb6fd34a94c100256aae5611b192a5f5ddc56b5ec`
  for preflight v1.
  The physical Topaz preflight log reported CP bases and control restored,
  SID pair OK, faults clear, and DetachedPending(2908160). The SMR was
  invalidated but the previous S2CR fields did not return. This establishes
  the live register check independently of cleanup. It does not establish
  a GPU memory access. Prefer the decoded milestones over OCR numbers.
- `./tools/build_submit.sh` builds and verifies the opt-in first command
  image (`NOX_GPU_PATH=submit`). It uses the SQE staging path with no ZAP,
  replaces the seed packet before starting CP, and first submits the A6xx
  ME_INIT and WHERE_AM_I packets from the local Linux a6xx_cp_init and
  update_shadow_rptr sequence. Only the CP-specific setup is implemented.
  This is experimental and may hang. The legacy SMR0 match for SIDs 0/1
  remains bound to CB0 until reboot to avoid detaching active DMA.
  The SQE and ring pages are read-only to the GPU. Only the result page and
  the v12 aligned scratch page are writable. The first WPTR publication is 12 dwords. The test allows
  10,000 observations spaced 10 µs apart per batch. Bootstrap requires shadow, RPTR and
  WPTR all equal to 12, idle status excluding the AHB master bit, no
  detected SMMU faults and no selected GPU errors. No retries, rendering,
  secure mode change or implicit reset. Hardware MMIO accesses may stall
  independently of the poll limit. The host model checks exact packet
  parity, setup readbacks, missing shadow writes, faults and timeout.
  First local build of `build-output/nox-boot-rpm-adreno-submit-v1.img`
  SHA-256 `de08113e11fb784ca29f123d150451e69644ffccb61f40ce56ed7bd9ab1dbfe6`.
  Topaz submit v1 stopped at CP_ROQ_THRESHOLDS_2 (word 0x8c2,
  decimal 2242), with zero readback before the second threshold write.
  No SQE start or WPTR publication occurred. FSR=0x400 carries only
  FORMAT, so fault address registers have no diagnostic value in this log.
  Linux a6xx_gpu.c programs ROQ2 then ROQ1 consecutively. Its state dump
  reads ROQ2 later. Neither observation establishes why Topaz returned zero.
- Submit v2 releases both GBIF halt requests and sets A610 QSB and client
  QoS before programming ROQ. After one paired write, read both thresholds
  up to 20 times with a 10 µs delay before each sample. Stop immediately
  on a nonzero mismatch or monitored IRQ error. The default profile requires
  exact ROQ2/ROQ1 values 0x00800060 and 0x40201b16 before continuing.
  `./tools/build_submit.sh roq` builds an experimental alternative for
  exactly 20 observations of zero ROQ2 with exact ROQ1. It warns before
  proceeding with an unverified queue size. This may hang the device.
  Neither variant retries a write. Both retain the shadow completion checks.
  The two historical image hashes are
  `ddd0721e5bd3b2eda6017746d98c30512522a74711608a70760bc742613615a7`
  (submit-v2) and
  `0504a7cff8396d75574559db3d56ca1347ea2d2105a89a9c3816c7590831332f`
  (roq-v1).
- On Topaz the paired ROQ setup reached SQE start. The next context
  check stopped before WPTR with FAR 0x40030000, FSR 0x406 and FSYNR0
  0x20043 (OCR). Per Linux arm-smmu.h this suggests an instruction read
  at L3 with TF and AFF set. PF is clear, so XN alone is unproven.
  Submit v3 and its optional roq-v2 variant clear XN only for the eight
  read-only SQE pages before enabling CB0. CPU permissions are unchanged.
  The ring and writable result remain GPU XN. Staging alone retains XN.
  After cleaning and invalidating the allocation, the CPU prints the SQE
  descriptors and checks the layout. With the previous root 0x700c9000,
  expect L1 0x700ca003, L2 0x700cb003 and L3 slot 48 0x700d9fc3.
  The root may move between builds. CPU readback cannot prove what the
  SMMU saw. A fault still stops submission and now includes decoded
  syndrome fields and the CPU descriptor for faults in the mapped L3 range.
- Topaz submit v3 reached CP shadow confirmed on poll 1 with all three
  pointers at 12 and no active fault. Submit v4 keeps that bootstrap
  and appends 16 CP_MEM_WRITE rows, one end marker and WHERE_AM_I to
  the pinned ring before launch. The second WPTR write (323) requires
  a clean context, idle CP and a result page containing only shadow 12.
  Completion checks all pointers, idle, faults and every result dword.
  Word 0 must be 323, words 64 through 319 contain a 16x16 N, word
  1023 must be 0x4e4f5802 and remaining words must be zero. The CPU
  supplies literal pixels and presents the verified GPU copy at 8x
  scale in the header. This tests CP transfers, without shaders or
  rasterization. No framebuffer mapping is exposed to the GPU.
- Topaz v4 displayed the N with all 256 pixels and guards verified,
  shadow/RPTR/WPTR 323, IRQ and GFSR zero, FSR format only. Submit v5
  attempts two additional batches with the same SMMU mappings. The first
  clears a linear 16x16 RGBA8 surface at 0x40020800 with CP_BLIT.
  The second overlays two solid rectangles forming a square O. Each
  requires a color flush event writing the batch target to 0x40020600,
  WHERE_AM_I, idle pointers at 360 then 391, and exact 4 KiB readback
  including the original N. Only the CPU presents verified results.
  No shaders, ZAP or direct scanout. The A610 CCU layout and blit state
  remain experimental. The host decoder checks packet boundaries, parity,
  registers, destination bounds and pixel results, without modeling CCU timing.
  Register definitions come from Linux msm/registers/adreno/a6xx.xml
  and adreno_pm4.xml. See also Mesa Turnip
  [r2d_setup_common and r2d_run](https://gitlab.freedesktop.org/mesa/mesa/-/blob/main/src/freedreno/vulkan/tu_clear_blit.cc)
  and [emit_rb_ccu_cntl](https://gitlab.freedesktop.org/mesa/mesa/-/blob/main/src/freedreno/vulkan/tu_cmd_buffer.cc).
- The v5 Topaz photo shows 360/360/360 and a mismatch at word 512
  (zero instead of 0xff29172b). Fence word 384 passed. No other A2D
  pixel value can be inferred. Submit v6 sets address modes for GRAS,
  RB, SP, TPL1 and HLSQ and includes PC/VFD and RB setup based on
  [Mesa A610 device data](https://gitlab.freedesktop.org/mesa/mesa/-/blob/main/src/freedreno/common/freedreno_devices.py).
  These are experimental changes. The clear, O and X end at dwords
  379, 410 and 562. The X reuses the O surface after its verified CPU
  snapshot. Each batch allows up to 100 snapshots for color visibility
  and fails immediately on guard corruption. Failure diagnostics include
  nonzero and matching pixel counts, fence, center and last pixel.
- Topaz v6 consumed the clear and its fence at 379, with all pixels
  still zero. Submit v7 first verifies a full 256-word CP_MEM_WRITE
  to the A2D destination (585). It stops if the seed or guards differ.
  The clear (651), O (687) and X (866) use additional cache invalidations,
  a render marker and debug labels based on
  [Freedreno fd6_blitter.cc](https://gitlab.freedesktop.org/mesa/mesa/-/blob/main/src/gallium/drivers/freedreno/a6xx/fd6_blitter.cc).
  Low-word deltas of RB events 23/28/39/40 from a6xx_perfcntrs.xml
  are diagnostic only. The probe leaves their selectors configured until
  reboot. No pixel result is inferred from a counter or a fence alone.
- Topaz v7 reported 203 RB cycles, 256 valid pixels and fence 651,
  yet all 256 destination words retained the seed. Submit v8 configures
  UCHE address mode, filter, ways and client PF before routing streams
  (local Linux a6xx_gpu.c). Each blit batch now follows the color flush
  with CACHE_FLUSH_TS without IRQ, writing a second sequence at 0x40020640.
  Both sequences, all pixels and guards must match at 658, 701 and 887.
  The CCU counters sample events 0, 5, 10, 27 and 28 from a6xx_perfcntrs.xml.
  Counters alone do not prove a system memory write. Hardware validation
  of this extra flush and the CCU counters is pending.
- Topaz v8 stopped before routing or SQE start at UCHE_CLIENT_PF (word
  0xe19), writing 0x81 and reading 1. Linux a6xx_gpu.c writes BIT(7)|1
  during init and consults this register for client identification on
  faults. Submit v9 accepts exactly 1 or 0x81 here with a single write.
  Other UCHE setup checks remain exact. On a CB0 fault the probe also
  prints FSYNR1 and the raw UCHE client value.
- Topaz v9 reached both fences at 658 with 64 CCU 2D reads and writes,
  256 RB pixels and all 256 seed words intact. Submit v10 follows local
  Linux a6xx_hw_init and a6xx_catalog.c for the UCHE write, trap and
  write-through boundaries and GMEM range 0x100000 through 0x120fff.
  Only GMEM page bounds are checked on readback. Two CP_REG_TO_MEM
  packets following the clear copy RB destination and GRAS corner
  registers into words 416 through 421 of the existing result page.
  Verify those words at 666 and retain them through 709 and 895. No
  additional SMMU mapping. Hardware readback and output remain unverified.
- Topaz v10 confirmed destination 0x40020800, pitch 1, corners 0 and
  0xf000f, and both fences at 666. All seed words remained unchanged.
  Submit v11 compares three disjoint writes at 722. A solid strip occupies
  words 768..831, a nearest copy of four N rows occupies 832..895, and
  a source-one/destination-zero blended clear uses 512..767. The copy
  uses the TPL1 linear setup from Mesa Turnip r2d_src_buffer, with pitch
  encoded in bits 9..23 per a6xx.xml. The six additional readbacks
  (422..427) capture RB control, pixel operation and four clear channels.
  Hardware counters aggregate all three operations. Per-path match
  counts are based on CPU readback. All checks must pass before the O
  and X at 765 and 951. Hardware validation is pending.
- Topaz v11 reached 722 with no matching solid, copy or blend pixels.
  Submit v12 adds one RW XN page at 0x40040000 backed by allocation
  offset 0xc000, with unmapped neighbors. It checks a 16x16 solid fill
  at 256-byte pitch and all 768 padding words. After both flushes,
  six single-source CP_MEM_TO_MEM packets sample two known controls
  and the four first pixels into result words 448..453. These samples
  are frozen at 778 and retained through 821 and 1007. They measure
  CP reads, not internal CCU contents. The CPU independently checks
  both pages. No framebuffer access is granted. Pending hardware test.
- Submit v13 splits the first render and sample submissions. At 741 the CPU
  reports both surfaces before CP_MEM_TO_MEM and checks all guard words.
  The two event timestamps for this batch are 781. At 781 both pages and
  six samples must pass before issuing O at 824 and X at 1010. The boot
  framebuffer still receives verified tiles through a CPU copy. See
  [the boot guide](SDCARD-BOOT.md#premier-envoi-de-commandes-adreno).
- `NOX_SCM_PROBE=1 ./build.sh sm6225 release` builds a separate query-only
  TrustZone inventory. It uses the fixed SMC64 convention probe, asks whether
  PAS authentication/reset, PAS support queries and the GPU SMMU aperture
  command exist, and—only if its support query exists—asks whether GPU PAS ID 13
  is supported. Those are at most five distinct value-only queries, each with
  four bounded attempts for the Qualcomm interrupted return. No arbitrary SCM
  command is exposed by the driver, and no PAS initialization, memory setup,
  authentication, reset or aperture-changing command is present. Five host tests
  check the exact function IDs, one-value argument metadata and query encodings.
  The probe halts before DPU-write setup, touch and microSD. Capability queries
  are not TrustZone firmware loading or Adreno hardware rendering. The release
  image is archived as `build-output/nox-boot-scm-query-readonly-v1.img`
  (SHA-256 `ac8c435287ef83e20f733431d9e5b9a0b4b85f5ea1459c697aa943e0951c40b5`).
  Its physical run on 2026-12-08 confirmed SMC64 and returned available=1 for
  PAS auth/reset, PAS support queries and the GPU SMMU aperture command, but
  supported=0 for GPU PAS 13. No mutable command followed. This zero is not a
  verdict that Adreno cannot work: neither Linux's Adreno loader nor the
  read-only MeowOS reference uses `PAS_IS_SUPPORTED` as its zap-load gate. The
  MeowOS Topaz driver implements PIL init/memory setup/auth-reset for PAS 13;
  that reference does not prove those operations on Nox, and they remain
  unexecuted here. A separate seven-test, non-executable zap plan describes the
  exact SMC64 INIT_IMAGE, MEM_SETUP and AUTH_AND_RESET descriptors and requires
  both SCM status and PAS result to be zero. Its state machine cannot reach
  authentication before validated segment copies and the final system DSB are
  recorded. It has no SMC instruction or firmware-copy implementation, does not
  gate on PAS_IS_SUPPORTED and is not connected to the query-only SCM probe.
- A bounded, allocation-free PM4 command-stream encoder covers type-4 register
  writes, type-7 NOP/wait packets, 64-bit-IOVA memory writes and indirect-buffer
  references. Its power-of-two CPU-side ringbuffer accepts only encoder-produced
  streams, tracks bounded read/write positions, leaves one empty marker slot and
  inserts CP_NOP padding rather than splitting a stream at wraparound. Failed
  appends are transactional; publishing the returned write position remains a
  separate hardware step exercised only by the fixed submit probe. Sixteen host tests check golden packet
  headers, parity, payload and capacity limits, address overflow, ring geometry,
  full/empty handling, exact-tail writes and wraparound without partial output.
  This is protocol preparation only: it has no MMIO access and does not
  initialize SQE, a hardware ringbuffer, the Adreno SMMU, firmware, clocks or
  power domains. Physical command completion awaits the submit probe.
- A pure A6xx ring-register plan distinguishes PM4 dword register numbers from
  byte MMIO offsets, splits 64-bit ring/RPTR-shadow IOVAs and derives the
  reference 32 KiB ring control value (`0x20c`, plus `NO_UPDATE` without extended
  APRIV). It validates alignment, overflow and ring/shadow overlap, and never
  emits the SQE-enable write. Six host tests cover the exact XML offsets,
  controls, write ordering and invalid layouts. The opt-in preflight probe
  uses the plan for the isolated register test described above.
- A pure Adreno-SMMU plan records the exact SM6225 DT descriptors for GPU SIDs
  0, 1 and 2, decodes SMR/S2CR validity and translation/bypass/fault routing,
  and bounds mapping/context reads to the 64-KiB device window using the layout
  that must first be decoded on hardware. Six tests cover stream masks, EXID
  validity, route types, context-bank limits and page/window overflows. It does
  not assume the DPU's SIDs or context addresses and performs no SMMU access.
- A firmware metadata validator handles the A630-family SQE file prefix and
  security/WHERE_AM_I version policy used for A610. The local reference firmware
  `a630_sqe.fw` (SHA-256 `413dbae60f122fe682a7c5500cb8788a6c0427b4c0b76abd6b08bb8061a10129`)
  was inspected on the host: version `0x206`, 32,500 payload bytes, accepted by
  the native-security-fix rule. The signed Topaz `a610_zap.mdt` and its `.b00`,
  `.b01` and `.b02` segments are also present in the reference firmware tree;
  the DTS reserves 8 KiB at `0x55b15000`. Six host tests cover prefix stripping,
  native and patched versions, malformed lengths and the firmware/region names.
  SQE staging is opt-in. TrustZone/PAS image
  authentication is not implemented (the separate probe only queries its
  availability). A bounded ELF32/MDT parser also validated
  the actual signed zap image on the host: entry `0x5000`, three program headers,
  packed 148-byte ELF metadata plus 6,712 hash bytes, one external 2,096-byte
  load segment, and a 4 KiB relocatable load range at `0x55b15000`. Its `.b00`
  and `.b01` files exactly match the packed MDT metadata and `.b02` matches the
  external load-segment size. Rechecking that real split image exposed and fixed
  an API ambiguity: `segment_source` now rejects non-loadable ELF/hash headers
  instead of misclassifying them as external `.b00/.b01` segments. Eight more
  tests cover split/inline sources, this metadata/load separation, relocation,
  reserved-region bounds, malformed ELF tables and missing hashes.
- Skeletons for scheduling, VFS, GICv3, timers, and other drivers.

The SD driver currently relies on bootloader-configured regulators. Graphics are
CPU-rendered into the ABL framebuffer or, in the opt-in flip build, a guarded
heap back buffer while retaining ABL's display pipeline. A one-shot DMA0-over-VIG0
composition diagnostic is physically validated. The opt-in persistent DMA0 touch
cursor has also passed a physical display/drag/release test, while its runtime
fallback remains untested on hardware. The two-layer fullscreen shell reached
userspace after a retry on physical hardware, but its first attempt hit the now
fixed init-memory exhaustion and that run did not validate the complete VIG0+DMA0
path. The memory-fixed v7 booted but lost touch because its fullscreen EL0
aliases overlapped the kernel's SDHCI and GENI I²C identity mappings. The v8
candidate moves those aliases above 4 GiB; its display and touch/navigation were
subsequently confirmed on physical hardware. There
is no general 2D accelerator or Adreno 3D driver. Wi-Fi, Bluetooth,
modem/mobile data, GPS, motion, and ambient-light sensing are not implemented. Multiple processes,
preemptive scheduling, and a full application environment are not implemented.

## Project structure

```text
nox/
├── kernel/              # no_std Rust kernel
│   └── src/arch/aarch64 # Entry, exceptions, MMU and device drivers
├── userspace/
│   └── init/            # Freestanding Rust PID 1, graphical shell and renderer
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

This runs 15 ELF parser tests, 14 ext4 parser/driver tests, eight DPU
selection/flush-planning tests, six SMMU layout/stream tests, six reversible
heap-framebuffer guard tests, three DPU flip-alias tests, 17 DMA0 overlay/cursor
planning/guard tests, 14 read-only GPUCC decoding/RCG-planning tests, five pure
CX/GX power-planning tests, seven read-only GCC GPU-clock decoding tests, eight
read-only RPM message-RAM tests, 16 pure GPU RPM resource/packet-plan tests, 15 pure
RPM GLINK handshake-plan tests, 12 pure RPM GLINK transport-plan tests, seven
end-to-end RPM pipeline integration tests (49 in their combined harness), 26
bounded RPM GLINK session/single-request/three/seven-request tests (77 in their combined harness),
five SCM query-only descriptor tests,
seven pure
zap PAS-planning tests, 16 Adreno
PM4 encoding/ringbuffer tests, six A6xx ring-register planning tests, six
Adreno-SMMU planning tests, six Adreno firmware metadata tests, eight Qualcomm
MDT layout tests, 11 FocalTech decoder
tests, and 11 shell gesture/navigation tests. It builds and boots the QEMU kernel through EL0,
verifies its SVC messages, invalid-pointer rejection and kernel/init RX/RW ELF
layouts, creates the production Topaz image, and checks four graphical shell
states in both debug and release with synthetic multitouch, card navigation,
Back, and scrolling. The release graphics pass also exercises the MMU/W^X path.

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
NOX-INIT: user pointer validation passed
```

### SM6225 graphics test in QEMU

This developer-only target skips the unavailable SDHCI controller and starts the
embedded init with the production SM6225 framebuffer mapping:

```bash
./build.sh sm6225_gfxtest debug
python3 tools/capture_gfxtest.py
```

Captures are written to `build-output/nox-home.png`, `nox-system.png`, and
`nox-scrolled.png`. The scenario injects two contacts with distinct tracking IDs
through syscall 6, moves and releases them, opens System, activates Back, then
scrolls to Radios and Sensors. It checks framebuffer structure and completed
redraws; it does not emulate or validate GENI I2C, the physical touchscreen, the
Topaz panel, or microSD boot. Syscall 5 remains available as a single-contact
interface. Two-contact physical input has since been confirmed separately by the
user on the default Topaz shell. Older images mislabeled as compositor builds did
not contain that feature, so those reports do not validate the VIG0+DMA0 shell.

### ELF64 parser tests

The architecture-independent parser has host tests for valid load segments,
truncated or inconsistent headers, invalid types, versions and entry sizes,
writable+executable segments, invalid alignment/congruence, page-overlapping
segments, missing or non-executable entry points, file and virtual-address
overflows, out-of-file segments, and `filesz` larger than `memsz`:

```bash
rustc --edition=2024 --test kernel/src/elf.rs -o build-output/nox-elf-tests
build-output/nox-elf-tests
```

### ext4 parser and in-memory driver tests

The host harness runs the extent and superblock tests plus the real directory,
inode, block-mapping and file-read path against a synthetic sector device. It
verifies a sparse `/sbin/init`, zero-filled holes, path/type errors, and inode
bounds without accessing the physical card:

```bash
rustc --edition=2024 --test kernel/src/fs/host_tests.rs \
  -o build-output/nox-ext4-tests
build-output/nox-ext4-tests
```

Coverage includes 48-bit block addresses, unwritten extents, a complete indexed
extent tree with sparse leaves, 32/64-bit geometry, group consistency, malformed
trees and directory records, and invalid filesystems. Directory reads require a
non-empty whole number of blocks and complete bounded records. The mounted
driver rejects inode numbers above `inodes_count` and block reads above
`blocks_count`.

An additional ignored test can read `/sbin/init` from an **unmounted** real ext4
partition. It opens the block device with `File::open` (read-only) and compares
every byte with a release build. Pass the ext4 partition itself, not the whole
card or a FAT partition:

```bash
./build.sh sm6225 release
rustc --edition=2024 --test kernel/src/fs/host_tests.rs \
  -o build-output/nox-ext4-card-tests
sudo env \
  NOX_TEST_EXT4_DEVICE=/dev/mmcblk0p2 \
  NOX_EXPECT_INIT="$PWD/build-output/nox-init.elf" \
  "$PWD/build-output/nox-ext4-card-tests" \
  reads_and_verifies_init_from_a_real_ext4_partition --ignored --nocapture
```

The normal test commands never open a block device; this test runs only when
explicitly requested with `--ignored`.

### FocalTech protocol tests

The report decoder is architecture-independent and can be tested on the host:

```bash
rustc --edition=2024 --test kernel/src/input/focaltech.rs \
  -o build-output/nox-focaltech-tests
build-output/nox-focaltech-tests
```

The tests cover idle/release frames, stale and unused slots, simultaneous
contacts and tracking IDs, reordered slots, release compaction, contacts beyond
`TD_STATUS` after a partial release, invalid contact counts, the coordinate
origin, fractional coordinate bits, and panel clamping.

### Xiaomi Topaz

The default build creates a Topaz Android v4 header directly. Its only
payload is the compressed NOX ARM64 kernel. Neither the build nor the
temporary boot requires U-Boot. The installed boot chain stays intact.

#### V55 desktop

Avoid the archived V50 image. Its DSP power test triggered a reboot on Topaz.
V51 checks the RPM channel and builds audio requests in RAM without sending them.
The separate SMP2P button still publishes the AP entry as in V49.
V54 checks seven GPU requests and ACKs and prepares 112 bytes locally.
After this check, a separate tap on Activer XO seul sends active and sleep
XO enable requests once. This experimental test can hang or reboot the phone.
XO votes remain until reset. V55 adds two manual steps after both ACKs.
Charger DSP invokes PAS 1 INIT_IMAGE and MEM_SETUP and copies the signed
segments to the reserved ADSP region. Demarrer DSP requests AUTH_AND_RESET.
Wait two seconds between actions. Tap Actualiser to sample SMP2P and GLINK.
These operations may also freeze or reset the device. No LPI votes, automatic
launch, retry, shutdown or speaker output. Use a fresh boot for each attempt.

Build from this directory. The desktop and its host tests use Python Pillow
with Inter SemiBold and Font Awesome 4 by Dave Gandy (OFL 1.1).
Debian packages are python3-pil, fonts-inter and fonts-font-awesome.
Override `NOX_FONT` or `NOX_ICONS` for alternative installation paths.
The atlas stores glyph bounds and rasterized control symbols. No font files are loaded from the phone.

```bash
./tools/build_submit.sh desktop
fastboot boot build-output/nox-boot-rpm-adreno-desktop-v55.img
```

The optional local fixture `../TakeOnMe.mp3` is decoded by FFmpeg at build
time. The generated PCM and the boot image contain the user's audio and
must stay local. The MP3 is not a repository dependency. Without it the
app reports an empty library. The mono 24 kHz S16LE asset is capped at
16 MiB. The Rust player converts it to dual mono 48 kHz, applies volume,
and supplies the preview meter. Open Musique in the app library. Tap or
drag the timeline, skip ten seconds, or pause via quick controls. The
preview clock continues behind other apps. There is no speaker output yet.
The Linux host can exercise the same renderer after building the desktop.

```bash
NOX_DESKTOP_PCM="$PWD/build-output/desktop.pcm" rustc --edition=2024 -O tools/music_preview.rs -o build-output/music-preview
build-output/music-preview | aplay -t raw -f S16_LE -c 2 -r 48000
```

The V55 desktop continues from the V31 scanout. A 32 MiB pinned allocation
holds three 1088 × 2400 RGBA layers in aligned 10 MiB slots. The desktop
maps the slots into CB0 at 0x42000000. Adreno fills static tiles and
composes cached pages into the existing 1080 × 2400 scanout in two fields.
Two additional pinned allocations (16 and 8 MiB) provide four 768 × 1568
app previews mapped read-only for the GPU at 0x44000000. Adreno clips and
composes the cached previews as cards move. The notification panel reuses
the same memory for up to twenty 960 × 198 cards. Each card includes text
and icon. Up to ten visible cards are copied back to front in a GPU batch.
The atlas is invalidated when Recents takes over the buffers. The list
range is redrawn only on row changes or a status change.
The CPU rasterizes text, curved edges, dynamic widgets and the back arrow.
There is no synchronized page flip. The active loop aims for 60 Hz.

Settings → About shows the render path and timings. If retired GPU
submissions fail pixel checks during page painting or composition, the
desktop switches to direct rendering. Faults and timeouts stop submission.
Status and navigation stay fixed while apps slide. The clock shows
elapsed session time. The dock and page indicator stay fixed between
launcher pages and disappear when entering the library.

- Settings → Ecran et code offers 10, 20, 30, 60, 90 (default) or 180 s.
  Dimming starts at 80% of the timeout. The lock view replaces the app
  before DCS brightness is set to zero. Button-only polling stays at 30 Hz.
  Power toggles blanking. A double tap wakes by default and both contacts are consumed.
  Disable it under Ecran et code for power-button-only wake. The two
  taps must each last at most 360 ms and be within 240 px on each axis,
  separated by 25–650 ms. With double tap enabled, polling starts immediately at up to 120 Hz for three seconds, then
  returns to 60 Hz idle and 90 Hz during a gesture. Waking leaves the lock screen in place.
- The optional 4–12 digit PIN requires confirmation and is only a UI
  lock. Use a disposable test code. It lives in ordinary RAM and does
  not protect storage or survive reboot. Five errors cause a 30 s pause.
  Enter the current PIN to remove it. Swipe from the edge to cancel setup.
- Volume keys (PON RESIN and GPIO5) and the right slider update a
  simulated level from 0 to 16. The PMIC buttons use read-only polling.
- Tests in the library can queue one or 50 local notifications, simulate
  media playback, test haptics, show notifications or clear demo state.
  Notifications cascade into place. Drag the list to unfold older
  cards. Swipe a card left or right to dismiss it. A short drag springs
  back. Tap dismissal and Effacer are also available. Playback only changes UI state. There is no audio output.
- Settings → Vibrations controls the PM6125 GPIO8 motor. Only the v5 SPMI
  arbiter and EE0-owned SID0 peripheral 0xc7 are supported. The GPIO
  subtype selects legacy or LV/MV output encoding. Pulses are synchronous
  (40 or 65 ms) with a 95 ms cooldown. Test and timer notifications use
  two 110 ms pulses about 100 ms apart from first cutoff to next onset.
  The event loop continues between pulses. The driver
  checks both levels and attempts cutoff even after a timeout. The status
  below the test shows a register diagnostic or the verified command
  duration. Electrical readback cannot confirm physical motion.
- In Recents (four most recent apps), drag right for older apps or left for newer ones. Tap a
  card to reopen it. Swipe up to remove its shortcut from Recents.
  Notes and timers remain in the current RAM session.
- The two shades and launcher track the drag. Release early to cancel.
  A bottom swipe while either shade is open only closes the shade, even
  after a hold. If opened over Recents, the shade returns to Home.
  A side chevron changes colour when Back will trigger.
- Swipe down from top left for notifications or top right for controls.
  Drag the vertical sun slider for brightness. Muted symbols represent
  missing drivers. Tap the network group for details or the moon to
  choose a focus mode. Swipe up to dismiss the panel.
- The four dock apps are Notes, Calculator, Clock and Settings. Battery
  and timer widgets link to Energy and the Clock timer. Networks,
  Energy, Focus and About share one Settings entry in the launcher.
- Swipe up quickly from the bottom for Home. Pause for 110 ms before
  releasing or swipe slowly over at least 380 ms for recent views.
  Swipe inward horizontally from either side for Back, away from the
  top and bottom gesture zones.
- Hold an app for two seconds in search, the library, the dock or the
  launcher. Drag onto the grid or dock, or to the right edge for a second
  launcher page. Drag a grid shortcut above the widgets to remove it.
  The library retains every app. Swipe left past the last launcher page
  for the library. In each category the first three icons open directly.
  Tap the miniature group or the category label to see the expanded
  four-column grid in alphabetical order. Tap search or pull down inside the library for the
  AZERTY keyboard, alphabet index and filtered list. Cancel returns to
  the library. Network entries report unavailable drivers.
- Integer calculator operations execute left to right. The stopwatch
  continues across page changes. Notes hold 144 characters in RAM.
- The power page shows gauge, charger and GPU temperature samples when
  available. The charger's configuration is never changed.

These are built-in views with shared in-memory state, without process
isolation, suspend or persistence. Rebooting loses the session. This
profile does not access UFS, microSD or A/B boot metadata. Keep it a
temporary boot while storage and slot confirmation are unavailable.

Run `NOX_PREVIEW=1 ./tools/test_adreno_submit.sh` to generate one PPM
per page in build-output using synthetic readings.
Run `NOX_FILM=1 build-output/desktop-tests gesture_film` after the tests
to simulate 300 frames in build-output/gesture.rgb (540 × 1200 RGB24,
30 fps, about 556 MiB). This exercises gesture geometry on the host.
Actual frame rate and motor behaviour require the Topaz.

#### V36 quick settings

For the V36 quick settings test, run from the NOX directory

```bash
./tools/build_submit.sh system
fastboot boot build-output/nox-boot-rpm-adreno-system-v36.img
```

After the motion test the touchscreen is active for 90 seconds. Adreno
draws the buttons, slider and battery icon into scanout, with pixel
verification on the first frame and every 60 updates. Other frames check
the border, two center rows and both GPU fences. The CPU only redraws
changed text cells. Touch polling targets 60 Hz. Power sampling pauses
during a gesture. A tap on minus or
plus changes the requested panel level by five percentage points. Drag
the slider for 5–80%. The 15% preset is unmeasured. DSI SENT means DSI0
completed a high-speed DCS 0x51 transfer. Verify visually on Topaz.
A DSI error locks further transfers until reboot. The last requested
level can persist until the panel resets.

SE1 reads SM5602 charge level, voltage and signed current (negative
during discharge) and BQ25890 input and charge status once per second.
Raw register values are hexadecimal. Missing or invalid readings show
as unavailable. Charger configuration and charge pumps are untouched.
No SIM or removable storage is required. Run `./tools/test_adreno_submit.sh`
for the host simulations.

Set `BOOT_REF` to use another working Topaz v4 image:

```bash
BOOT_REF=/path/to/reference.img ./build.sh sm6225 debug
fastboot boot build-output/nox-boot.img
```

`fastboot boot` does not flash the phone. Prefer it while the kernel is highly
experimental. Add `release` instead of `debug` for an optimized build. Physical
Topaz images are linked at `0x70080000`, the address where this ABL places the
payload; Rust vtables and other absolute pointers require that exact base.

The read-only DPU inventory, identical-address shadow diagnostic and
source-only identical-frame commit are separate opt-ins:

```bash
NOX_DPU_PROBE=1 ./build.sh sm6225 release
NOX_DPU_SHADOW_PROBE=1 ./build.sh sm6225 release
NOX_DPU_COMMIT_PROBE=1 ./build.sh sm6225 release
NOX_SMMU_PROBE=1 ./build.sh sm6225 release
NOX_HEAP_FB_PROBE=1 ./build.sh sm6225 release
NOX_OVERLAY_PROBE=1 ./build.sh sm6225 release
NOX_OVERLAY_FULLSCREEN=1 ./build.sh sm6225 release
```

These diagnostics halt after displaying their results. The second performs one
identical-address write only after all source guards pass. The third adds one
selected-pipe `CTL_FLUSH` only after a correct readback and an idle flush
register. The SMMU inventory only reads display stream mappings and selected
context banks. The heap diagnostic alone temporarily selects a different VIG0
source after all identity-path guards pass, then restores ABL. The final overlay
probe is exclusive with the other write diagnostics and adds the temporary DMA0
composition described above. None enables a general hardware renderer or
tear-free page flipping.

The persistent shell cursor is a separate non-halting opt-in and requires the
matching `/sbin/init` from the same build on the microSD root filesystem:

```bash
NOX_DPU_OVERLAY=1 ./build.sh sm6225 release
fastboot boot build-output/nox-boot.img
```

## microSD root filesystem

The intended layout is a small FAT32 boot partition and a Linux-type ext4 root
partition. The kernel discovers the first MBR partition of type `0x83`, mounts
it read-only, and attempts to load `/sbin/init`.

See [SDCARD-BOOT.md](SDCARD-BOOT.md) for the current layout, driver limits, and
installation instructions. The QEMU build embeds the same `nox-init` binary so
that EL0 execution can be tested without an SD card.

## License

MIT. See [LICENSE](LICENSE).
