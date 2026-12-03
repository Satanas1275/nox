/*
 * Nox Kernel Entry Point - ARM64
 * Boots from EL2 (QEMU) or EL3 (real hardware) -> EL1 (kernel)
 */

.section ".text._start", "ax"
.global _start
_start:
    /* x0 = DTB address (from bootloader/fastboot) */
    /* x1 = boot CPU ID (MPIDR_EL1) */
    /* x2 = kernel physical base */

    /* Very early UART output for debugging */
    /* PL011 UART at 0x09000000 - use x18 as base (platform register, not overwritten) */
    mov x18, #0x09000000
    mov x20, #0x53  /* 'S' */
    strb w20, [x18]
    mov x20, #0x74  /* 't' */
    strb w20, [x18]
    mov x20, #0x61  /* 'a' */
    strb w20, [x18]
    mov x20, #0x72  /* 'r' */
    strb w20, [x18]
    mov x20, #0x74  /* 't' */
    strb w20, [x18]
    mov x20, #0x0A  /* '\n' */
    strb w20, [x18]

    /* Save DTB pointer early */
    mrs x19, mpidr_el1
    and x19, x19, #0xFF  /* Affinity 0 = CPU ID */
    mov x20, x0          /* Save DTB address */

    /* Debug: after DTB save */
    mov x1, #0x31  /* '1' */
    strb w1, [x18]
    mov x1, #0x0A  /* '\n' */
    strb w1, [x18]

    /* Check CurrentEL */
    mrs x0, CurrentEL

    /* Debug: CurrentEL value */
    mov x1, #0x43  /* 'C' */
    strb w1, [x18]
    /* Print lower 2 bits as hex */
    and x2, x0, #3
    cmp x2, #0
    b.eq print_el0
    cmp x2, #1
    b.eq print_el1
    cmp x2, #2
    b.eq print_el2
    cmp x2, #3
    b.eq print_el3

print_el0:
    mov x1, #0x30  /* '0' */
    strb w1, [x18]
    b print_el_done

print_el1:
    mov x1, #0x31  /* '1' */
    strb w1, [x18]
    b print_el_done

print_el2:
    mov x1, #0x32  /* '2' */
    strb w1, [x18]
    b print_el_done

print_el3:
    mov x1, #0x33  /* '3' */
    strb w1, [x18]
    b print_el_done

print_el_done:
    mov x1, #0x0A  /* '\n' */
    strb w1, [x18]

    /* Disable MMU and caches if enabled */
    mrs x0, sctlr_el2

    /* Debug: after MRS SCTLR_EL2 */
    mov x1, #0x61  /* 'a' */
    strb w1, [x18]
    mov x1, #0x0A  /* '\n' */
    strb w1, [x18]

    bic x0, x0, #(1 << 0)   /* M=0: disable MMU */

    /* Debug: after BIC M */
    mov x1, #0x62  /* 'b' */
    strb w1, [x18]
    mov x1, #0x0A  /* '\n' */
    strb w1, [x18]

    bic x0, x0, #(1 << 2)   /* C=0: disable data cache */

    /* Debug: after BIC C */
    mov x1, #0x63  /* 'c' */
    strb w1, [x18]
    mov x1, #0x0A  /* '\n' */
    strb w1, [x18]

    bic x0, x0, #(1 << 12)  /* I=0: disable instruction cache */

    /* Debug: after BIC I */
    mov x1, #0x64  /* 'd' */
    strb w1, [x18]
    mov x1, #0x0A  /* '\n' */
    strb w1, [x18]

    msr sctlr_el2, x0

    /* Debug: after MSR SCTLR_EL2 */
    mov x1, #0x65  /* 'e' */
    strb w1, [x18]
    mov x1, #0x0A  /* '\n' */
    strb w1, [x18]

    isb

    /* Debug: after ISB */
    mov x1, #0x66  /* 'f' */
    strb w1, [x18]
    mov x1, #0x0A  /* '\n' */
    strb w1, [x18]

    /* Debug: after SCTLR_EL2 */
    mov x1, #0x32  /* '2' */
    strb w1, [x18]
    mov x1, #0x0A  /* '\n' */
    strb w1, [x18]

    /* Configure exception vectors */
    adr x0, vectors_el2
    msr vbar_el2, x0
    isb

    /* Debug: after VBAR_EL2 */
    mov x1, #0x33  /* '3' */
    strb w1, [x18]
    mov x1, #0x0A  /* '\n' */
    strb w1, [x18]

    /* Enable FP/SIMD at EL2 */
    mrs x0, cptr_el2
    bic x0, x0, #(1 << 10)  /* TFP=0: don't trap FP/SIMD */
    msr cptr_el2, x0
    isb

    /* Debug: after CPTR_EL2 */
    mov x1, #0x34  /* '4' */
    strb w1, [x18]
    mov x1, #0x0A  /* '\n' */
    strb w1, [x18]

    /* Configure HCR_EL2 for EL1 hosting */
    mrs x0, hcr_el2
    orr x0, x0, #(1 << 31)  /* RW=1: EL1 is AArch64 */
    /* E2H=0: not using EL2 host mode */
    orr x0, x0, #(1 << 28)  /* ID=1: stage 2 translation disabled */
    orr x0, x0, #(1 << 7)   /* AMO=1: override SError routing */
    orr x0, x0, #(1 << 6)   /* IMO=1: override IRQ routing */
    orr x0, x0, #(1 << 5)   /* FMO=1: override FIQ routing */
    msr hcr_el2, x0
    isb

    /* Debug: after HCR_EL2 */
    mov x1, #0x35  /* '5' */
    strb w1, [x18]
    mov x1, #0x0A  /* '\n' */
    strb w1, [x18]

    /* Disable stage 2 translation */
    msr vttbr_el2, xzr
    msr vtcr_el2, xzr
    isb

    /* Debug: after stage 2 disable */
    mov x1, #0x36  /* '6' */
    strb w1, [x18]
    mov x1, #0x0A  /* '\n' */
    strb w1, [x18]

    /* Set up EL1 registers */
    msr sctlr_el1, xzr      /* Disable MMU/caches at EL1 */
    mov x0, #0x300000
    msr cpacr_el1, x0       /* Enable FP/SIMD at EL1 */
    isb

    /* Debug: after EL1 regs */
    mov x1, #0x37  /* '7' */
    strb w1, [x18]
    mov x1, #0x0A  /* '\n' */
    strb w1, [x18]

    /* Set up exception vectors for EL1 */
    adr x0, vectors_el1
    msr vbar_el1, x0
    isb

    /* Debug: after VBAR_EL1 */
    mov x1, #0x38  /* '8' */
    strb w1, [x18]
    mov x1, #0x0A  /* '\n' */
    strb w1, [x18]

    /* Set up stack pointer for EL1 (will be per-CPU later) */
    ldr x0, =__stacks_end
    msr sp_el1, x0

    /* Debug: after SP_EL1 */
    mov x1, #0x39  /* '9' */
    strb w1, [x18]
    mov x1, #0x0A  /* '\n' */
    strb w1, [x18]

    /* Zero BSS section - CRITICAL for Rust statics! */
    ldr x0, =__bss_start
    ldr x1, =__bss_end
    mov x2, #0
bss_clear_loop:
    cmp x0, x1
    b.hs bss_clear_done
    str x2, [x0], #8
    b bss_clear_loop
bss_clear_done:

    /* Debug: after BSS clear */
    mov x1, #0x42  /* 'B' */
    strb w1, [x18]
    mov x1, #0x0A  /* '\n' */
    strb w1, [x18]

    /* ===== SIMPLE TEST: Call kernel_init directly from EL2 ===== */
    /* Print 'K' for kernel_init */
    mov x16, #0x09000000
    mov x17, #0x4B  /* 'K' */
    strb w17, [x16]

    /* Set up SP for Rust stack - use mov sp instead of msr sp_el2 */
    ldr x0, =__stacks_end
    mov sp, x0

    /* Print 'S' for stack set */
    mov x16, #0x09000000
    mov x17, #0x53  /* 'S' */
    strb w17, [x16]

    /* Pass DTB address in x0, CPU ID in x1 */
    mov x0, x20
    mov x1, x19

    /* Print 'A' for args set */
    mov x16, #0x09000000
    mov x17, #0x41  /* 'A' */
    strb w17, [x16]

    /* Print 'B' for before BL */
    mov x16, #0x09000000
    mov x17, #0x42  /* 'B' */
    strb w17, [x16]

    /* Call kernel_init directly from EL2 */
    bl kernel_init

    /* Print 'R' for returned (should not happen) */
    mov x16, #0x09000000
    mov x17, #0x52  /* 'R' */
    strb w17, [x16]

    /* Should not return */
    b .

/* ===== Exception Vectors - EL2 ===== */
.section ".text.vectors_el2", "ax"
.global vectors_el2
vectors_el2:
    .align 11  /* 2KB alignment */
    /* Synchronous */
    b   el2_sync
    .fill 0x80 - (. - vectors_el2), 1, 0
    /* IRQ */
    b   el2_irq
    .fill 0x100 - (. - vectors_el2), 1, 0
    /* FIQ */
    b   el2_fiq
    .fill 0x180 - (. - vectors_el2), 1, 0
    /* SError */
    b   el2_serror
    .fill 0x200 - (. - vectors_el2), 1, 0

el2_sync:
el2_irq:
el2_fiq:
el2_serror:
    /* Log and halt */
    mrs x0, esr_el2
    mrs x1, elr_el2
    mrs x2, spsr_el2
    b   .

/* ===== Exception Vectors - EL1 ===== */
.section ".text.vectors_el1", "ax"
.global vectors_el1
vectors_el1:
    .align 11
    /* Synchronous */
    b   el1_sync
    .fill 0x80 - (. - vectors_el1), 1, 0
    /* IRQ */
    b   el1_irq
    .fill 0x100 - (. - vectors_el1), 1, 0
    /* FIQ */
    b   el1_fiq
    .fill 0x180 - (. - vectors_el1), 1, 0
    /* SError */
    b   el1_serror
    .fill 0x200 - (. - vectors_el1), 1, 0

el1_sync:
    /* Debug: EL1 sync exception! */
    mov x16, #0x09000000
    mov x17, #0x53  /* 'S' */
    strb w17, [x16]
    mov x17, #0x79  /* 'y' */
    strb w17, [x16]
    mov x17, #0x6E  /* 'n' */
    strb w17, [x16]
    mov x17, #0x63  /* 'c' */
    strb w17, [x16]
    mov x17, #0x0A  /* '\n' */
    strb w17, [x16]

    /* Save context, call rust handler */
    stp x0, x1, [sp, #-16]!
    stp x2, x3, [sp, #-16]!
    stp x4, x5, [sp, #-16]!
    stp x6, x7, [sp, #-16]!
    stp x8, x9, [sp, #-16]!
    stp x10, x11, [sp, #-16]!
    stp x12, x13, [sp, #-16]!
    stp x14, x15, [sp, #-16]!
    stp x16, x17, [sp, #-16]!
    stp x18, x19, [sp, #-16]!
    stp x20, x21, [sp, #-16]!
    stp x22, x23, [sp, #-16]!
    stp x24, x25, [sp, #-16]!
    stp x26, x27, [sp, #-16]!
    stp x28, x29, [sp, #-16]!
    mrs x29, sp_el0
    stp x29, x30, [sp, #-16]!

    /* x0 = ESR, x1 = ELR, x2 = SPSR */
    mrs x0, esr_el1
    mrs x1, elr_el1
    mrs x2, spsr_el1
    bl  rust_exception_handler

    /* Restore and eret */
    ldp x29, x30, [sp], #16
    msr sp_el0, x29
    ldp x28, x29, [sp], #16
    ldp x26, x27, [sp], #16
    ldp x24, x25, [sp], #16
    ldp x22, x23, [sp], #16
    ldp x20, x21, [sp], #16
    ldp x18, x19, [sp], #16
    ldp x16, x17, [sp], #16
    ldp x14, x15, [sp], #16
    ldp x12, x13, [sp], #16
    ldp x10, x11, [sp], #16
    ldp x8, x9, [sp], #16
    ldp x6, x7, [sp], #16
    ldp x4, x5, [sp], #16
    ldp x2, x3, [sp], #16
    ldp x0, x1, [sp], #16
    eret

el1_irq:
    /* Save minimal context, call irq handler */
    stp x0, x1, [sp, #-16]!
    stp x2, x3, [sp, #-16]!
    stp x4, x5, [sp, #-16]!
    stp x6, x7, [sp, #-16]!
    stp x8, x9, [sp, #-16]!
    stp x10, x11, [sp, #-16]!
    stp x12, x13, [sp, #-16]!
    stp x14, x15, [sp, #-16]!
    stp x16, x17, [sp, #-16]!
    stp x18, x19, [sp, #-16]!
    stp x20, x21, [sp, #-16]!
    stp x22, x23, [sp, #-16]!
    stp x24, x25, [sp, #-16]!
    stp x26, x27, [sp, #-16]!
    stp x28, x29, [sp, #-16]!
    mrs x29, sp_el0
    stp x29, x30, [sp, #-16]!

    bl  rust_irq_handler

    ldp x29, x30, [sp], #16
    msr sp_el0, x29
    ldp x28, x29, [sp], #16
    ldp x26, x27, [sp], #16
    ldp x24, x25, [sp], #16
    ldp x22, x23, [sp], #16
    ldp x20, x21, [sp], #16
    ldp x18, x19, [sp], #16
    ldp x16, x17, [sp], #16
    ldp x14, x15, [sp], #16
    ldp x12, x13, [sp], #16
    ldp x10, x11, [sp], #16
    ldp x8, x9, [sp], #16
    ldp x6, x7, [sp], #16
    ldp x4, x5, [sp], #16
    ldp x2, x3, [sp], #16
    ldp x0, x1, [sp], #16
    eret

el1_fiq:
el1_serror:
    b .

/* External Rust functions */
.extern rust_exception_handler
.extern rust_irq_handler
.extern kernel_init
.extern rust_test_function