//! ARM64 System Register Definitions
//! Based on ARM ARM and Linux kernel headers for SM6225

use tock_registers::{register_bitfields, register_structs, registers::*};

// ===== System Control Registers =====

register_bitfields![u64,
    SCTLR_EL1 [
        M   OFFSET(0) NUMBITS(1) [],  // MMU enable
        A   OFFSET(1) NUMBITS(1) [],  // Alignment check
        C   OFFSET(2) NUMBITS(1) [],  // Data cache enable
        SA  OFFSET(3) NUMBITS(1) [],  // Stack alignment check
        SA0 OFFSET(4) NUMBITS(1) [],  // Stack alignment check EL0
        CP15BEN OFFSET(5) NUMBITS(1) [], // CP15 barrier enable
        LSMAOE OFFSET(6) NUMBITS(1) [], // Load/Store Multiple Atomic
        ITD  OFFSET(7) NUMBITS(1) [],  // IT Disable
        SED  OFFSET(8) NUMBITS(1) [],  // SETEND Disable
        UNA  OFFSET(9) NUMBITS(1) [],  // Unaligned access enable
        UMA  OFFSET(10) NUMBITS(1) [], // User Mask Access
        WXN  OFFSET(19) NUMBITS(1) [], // Write permission implies XN
        I    OFFSET(12) NUMBITS(1) [], // Instruction cache enable
        EE   OFFSET(25) NUMBITS(1) [], // Exception Endianness
        E0E  OFFSET(24) NUMBITS(1) [], // EL0 Endianness
        UCI  OFFSET(26) NUMBITS(1) [], // Traps EL0 cache ops
        EIS  OFFSET(27) NUMBITS(1) [], // Exception Entry Stack
        DSSBS OFFSET(28) NUMBITS(1) [], // Default PSTATE.SSBS
        TCF  OFFSET(29) NUMBITS(1) [], // Traps EL0 CTR access
        TWE  OFFSET(31) NUMBITS(1) [], // Traps EL0 WFE
        TWI  OFFSET(30) NUMBITS(1) [], // Traps EL0 WFI
    ],
    HCR_EL2 [
        VM    OFFSET(0) NUMBITS(1) [],  // Virtualization enable
        SWIO  OFFSET(1) NUMBITS(1) [],  // Set/Way Invalidation Override
        PTW   OFFSET(2) NUMBITS(1) [],  // Protected Table Walk
        FMO   OFFSET(3) NUMBITS(1) [],  // FIQ routing
        IMO   OFFSET(4) NUMBITS(1) [],  // IRQ routing
        AMO   OFFSET(5) NUMBITS(1) [],  // SError routing
        VF    OFFSET(6) NUMBITS(1) [],  // Virtualization Faults
        RW    OFFSET(31) NUMBITS(1) [], // EL1 is AArch64
        E2H   OFFSET(34) NUMBITS(1) [], // EL2 Host mode
        ID    OFFSET(28) NUMBITS(1) [], // Stage 2 translation disable
        CD    OFFSET(29) NUMBITS(1) [], // Stage 2 cache disable
        TDZ   OFFSET(30) NUMBITS(1) [], // Trap DC ZVA
        TGE   OFFSET(27) NUMBITS(1) [], // Trap General Exceptions
        TVM   OFFSET(26) NUMBITS(1) [], // Trap VM ops
        TTLB  OFFSET(25) NUMBITS(1) [], // Trap TLB ops
        TPU   OFFSET(24) NUMBITS(1) [], // Trap cache ops
        TPCP  OFFSET(23) NUMBITS(1) [], // Trap SVE
        TOCU  OFFSET(22) NUMBITS(1) [], // Trap DC CVAU
        TSCXT OFFSET(21) NUMBITS(1) [], // Trap SVE context
        TWEDEL OFFSET(20) NUMBITS(1) [], // Trap WFE delay
        TWI   OFFSET(19) NUMBITS(1) [], // Trap WFI
        TWED  OFFSET(18) NUMBITS(1) [], // Trap WFE
        TIDCP OFFSET(17) NUMBITS(1) [], // Trap CP15DISABLE
        TID3  OFFSET(16) NUMBITS(1) [], // Trap ID regs
        TID2  OFFSET(15) NUMBITS(1) [], // Trap ID regs
        TID1  OFFSET(14) NUMBITS(1) [], // Trap ID regs
        TID0  OFFSET(13) NUMBITS(1) [], // Trap ID regs
        TWE   OFFSET(12) NUMBITS(1) [], // Trap WFE
        API   OFFSET(10) NUMBITS(1) [], // API enable
        ATA   OFFSET(9) NUMBITS(1) [],  // ATA enable
        AT    OFFSET(8) NUMBITS(1) [],  // AT enable
        VS    OFFSET(7) NUMBITS(1) [],  // Virtual SError
        VI    OFFSET(6) NUMBITS(1) [],  // Virtual IRQ
        VFIQ  OFFSET(5) NUMBITS(1) [],  // Virtual FIQ
        VSE   OFFSET(4) NUMBITS(1) [],  // Virtual SError Enable
        VIE   OFFSET(3) NUMBITS(1) [],  // Virtual IRQ Enable
        VFIE  OFFSET(2) NUMBITS(1) [],  // Virtual FIQ Enable
    ],
    TCR_EL1 [
        T0SZ  OFFSET(0) NUMBITS(6) [],  // TTBR0 size offset
        T1SZ  OFFSET(16) NUMBITS(6) [], // TTBR1 size offset
        TG0   OFFSET(14) NUMBITS(2) [], // TTBR0 granule
        TG1   OFFSET(30) NUMBITS(2) [], // TTBR1 granule
        SH0   OFFSET(12) NUMBITS(2) [], // TTBR0 shareability
        SH1   OFFSET(28) NUMBITS(2) [], // TTBR1 shareability
        ORGN0 OFFSET(8) NUMBITS(2) [],  // TTBR0 outer cache
        ORGN1 OFFSET(24) NUMBITS(2) [], // TTBR1 outer cache
        IRGN0 OFFSET(6) NUMBITS(2) [],  // TTBR0 inner cache
        IRGN1 OFFSET(22) NUMBITS(2) [], // TTBR1 inner cache
        EPD0  OFFSET(7) NUMBITS(1) [],  // TTBR0 disable
        EPD1  OFFSET(23) NUMBITS(1) [], // TTBR1 disable
        IPS   OFFSET(32) NUMBITS(6) [], // Intermediate PA size
        AS    OFFSET(36) NUMBITS(1) [], // ASID size (16-bit)
        TBI0  OFFSET(37) NUMBITS(1) [], // Top byte ignore TTBR0
        TBI1  OFFSET(38) NUMBITS(1) [], // Top byte ignore TTBR1
        TBID0 OFFSET(39) NUMBITS(1) [], // Top byte ignore disable TTBR0
        TBID1 OFFSET(40) NUMBITS(1) [], // Top byte ignore disable TTBR1
        HD    OFFSET(41) NUMBITS(1) [], // Hardware dirti
        HA    OFFSET(42) NUMBITS(1) [], // Hardware access
        TB0   OFFSET(43) NUMBITS(1) [], // Top byte 0
        TB1   OFFSET(44) NUMBITS(1) [], // Top byte 1
    ],
    MAIR_EL1 [
        ATTR0 OFFSET(0) NUMBITS(8) [],
        ATTR1 OFFSET(8) NUMBITS(8) [],
        ATTR2 OFFSET(16) NUMBITS(8) [],
        ATTR3 OFFSET(24) NUMBITS(8) [],
        ATTR4 OFFSET(32) NUMBITS(8) [],
        ATTR5 OFFSET(40) NUMBITS(8) [],
        ATTR6 OFFSET(48) NUMBITS(8) [],
        ATTR7 OFFSET(56) NUMBITS(8) [],
    ],
    ESR_EL1 [
        EC    OFFSET(26) NUMBITS(6) [], // Exception Class
        IL    OFFSET(25) NUMBITS(1) [], // Instruction Length
        ISS   OFFSET(0) NUMBITS(25) [], // Syndrome
    ],
    FAR_EL1 [
        ADDRESS OFFSET(0) NUMBITS(64) [],
    ],
    VBAR_EL1 [
        ADDRESS OFFSET(0) NUMBITS(64) [],
    ],
    SP_EL0 [
        ADDRESS OFFSET(0) NUMBITS(64) [],
    ],
    SP_EL1 [
        ADDRESS OFFSET(0) NUMBITS(64) [],
    ],
    ELR_EL1 [
        ADDRESS OFFSET(0) NUMBITS(64) [],
    ],
    SPSR_EL1 [
        VALUE OFFSET(0) NUMBITS(64) [],
    ],
    CURRENT_EL [
        EL OFFSET(2) NUMBITS(2) [],
    ],
    MPIDR_EL1 [
        AFF0 OFFSET(0) NUMBITS(8) [],
        AFF1 OFFSET(8) NUMBITS(8) [],
        AFF2 OFFSET(16) NUMBITS(8) [],
        AFF3 OFFSET(32) NUMBITS(8) [],
        U    OFFSET(30) NUMBITS(1) [], // Uniprocessor
        MT   OFFSET(31) NUMBITS(1) [], // Multiprocessing
    ],
    CPACR_EL1 [
        FPEN  OFFSET(20) NUMBITS(2) [], // FP/SIMD enable
        ZEN   OFFSET(16) NUMBITS(2) [], // SVE enable
        TTA   OFFSET(28) NUMBITS(1) [], // Trace trap
    ],
    CPTR_EL2 [
        TFP   OFFSET(10) NUMBITS(1) [], // Trap FP/SIMD
        TCPAC OFFSET(31) NUMBITS(1) [], // Trap CPACR
        TTA   OFFSET(28) NUMBITS(1) [], // Trap Trace
        TZ    OFFSET(24) NUMBITS(1) [], // Trap SVE
    ],
];

// ===== GIC System Registers =====

register_bitfields![u32,
    GICD_CTLR [
        EnableGrp0 OFFSET(0) NUMBITS(1) [],
        EnableGrp1 OFFSET(1) NUMBITS(1) [],
        EnableGrp1NS OFFSET(2) NUMBITS(1) [],
        EnableGrp1S  OFFSET(3) NUMBITS(1) [],
        ARE_NS       OFFSET(4) NUMBITS(1) [], // Affinity Routing Enable
        ARE_S        OFFSET(5) NUMBITS(1) [],
        DS           OFFSET(6) NUMBITS(1) [], // Disable Security
        E1NWF        OFFSET(7) NUMBITS(1) [], // Enable 1 of N Wakeup Fast
        RW           OFFSET(31) NUMBITS(1) [], // Register Write enable
    ],
    GICD_TYPER [
        ITLinesNumber OFFSET(0) NUMBITS(5) [],
        CPUNumber     OFFSET(5) NUMBITS(3) [],
        SecurityExtn  OFFSET(10) NUMBITS(1) [],
        LPIS          OFFSET(17) NUMBITS(1) [],
        DirectLPI     OFFSET(18) NUMBITS(1) [],
        SPIS          OFFSET(19) NUMBITS(1) [],
        PPIS          OFFSET(20) NUMBITS(1) [],
        SGIS          OFFSET(21) NUMBITS(1) [],
        MBI           OFFSET(22) NUMBITS(1) [],
        PRIBits       OFFSET(23) NUMBITS(2) [],
        IDBits        OFFSET(25) NUMBITS(3) [],
    ],
    GICD_IGROUPR [
        GROUP OFFSET(0) NUMBITS(32) [],
    ],
    GICD_ISENABLER [
        ENABLE OFFSET(0) NUMBITS(32) [],
    ],
    GICD_ICENABLER [
        DISABLE OFFSET(0) NUMBITS(32) [],
    ],
    GICD_ISPENDR [
        PEND OFFSET(0) NUMBITS(32) [],
    ],
    GICD_ICPENDR [
        DISABLE OFFSET(0) NUMBITS(32) [],
    ],
    GICD_ISACTIVER [
        ACTIVE OFFSET(0) NUMBITS(32) [],
    ],
    GICD_ICACTIVER [
        DISABLE OFFSET(0) NUMBITS(32) [],
    ],
    GICD_IPRIORITYR [
        PRIORITY OFFSET(0) NUMBITS(8) [],
    ],
    GICD_ITARGETSR [
        TARGET OFFSET(0) NUMBITS(8) [],
    ],
    GICD_ICFGR [
        CONFIG OFFSET(0) NUMBITS(2) [],
    ],
    GICD_IGRPMODR [
        GRPMOD OFFSET(0) NUMBITS(32) [],
    ],
    GICR_CTLR [
        EnableGrp0 OFFSET(0) NUMBITS(1) [],
        EnableGrp1 OFFSET(1) NUMBITS(1) [],
        EnableGrp1NS OFFSET(2) NUMBITS(1) [],
    ],
    GICR_WAKER [
        ProcessorSleep OFFSET(0) NUMBITS(1) [],
        ChildrenAsleep OFFSET(1) NUMBITS(1) [],
    ],
    ICC_SRE_EL1 [
        SRE   OFFSET(0) NUMBITS(1) [], // System Register Enable
        DIB   OFFSET(1) NUMBITS(1) [], // Disable IRQ Bypass
        DFB   OFFSET(2) NUMBITS(1) [], // Disable FIQ Bypass
    ],
    ICC_CTLR_EL1 [
        CBPR_OFF  OFFSET(0) NUMBITS(1) [], // Common Binary Point Register
        EOImode   OFFSET(1) NUMBITS(1) [], // EOI Mode
        PriorityMask OFFSET(2) NUMBITS(1) [], // Priority Mask
    ],
    ICC_PMR_EL1 [
        PriorityMask OFFSET(0) NUMBITS(8) [],
    ],
    ICC_IAR1_EL1 [
        INTID OFFSET(0) NUMBITS(24) [],
    ],
    ICC_EOIR1_EL1 [
        INTID OFFSET(0) NUMBITS(24) [],
    ],
    ICC_DIR_EL1 [
        INTID OFFSET(0) NUMBITS(24) [],
    ],
    ICC_RPR_EL1 [
        Priority OFFSET(0) NUMBITS(8) [],
    ],
];

// ===== Generic Timer Registers =====

register_bitfields![u64,
    CNTFRQ_EL0 [
        FREQ OFFSET(0) NUMBITS(32) [],
    ],
    CNTVCT_EL0 [
        VALUE OFFSET(0) NUMBITS(64) [],
    ],
    CNTPCT_EL0 [
        VALUE OFFSET(0) NUMBITS(64) [],
    ],
    CNTP_TVAL_EL0 [
        VALUE OFFSET(0) NUMBITS(64) [],
    ],
    CNTP_CTL_EL0 [
        ENABLE OFFSET(0) NUMBITS(1) [],
        IMASK  OFFSET(1) NUMBITS(1) [],
        ISTATUS OFFSET(2) NUMBITS(1) [],
    ],
    CNTV_TVAL_EL0 [
        VALUE OFFSET(0) NUMBITS(64) [],
    ],
    CNTV_CTL_EL0 [
        ENABLE OFFSET(0) NUMBITS(1) [],
        IMASK  OFFSET(1) NUMBITS(1) [],
        ISTATUS OFFSET(2) NUMBITS(1) [],
    ],
    CNTHCTL_EL2 [
        EL1PCEN OFFSET(0) NUMBITS(1) [], // EL1 Physical Counter Enable
        EL1PCTEN OFFSET(1) NUMBITS(1) [], // EL1 Physical Timer Enable
        EL1VCTEN OFFSET(2) NUMBITS(1) [], // EL1 Virtual Counter Enable
        EL1VPTEN OFFSET(3) NUMBITS(1) [], // EL1 Virtual Timer Enable
        EVNTI   OFFSET(4) NUMBITS(4) [], // Event Stream Select
        EVNTDIR OFFSET(8) NUMBITS(1) [], // Event Stream Direction
        EL0VCTEN OFFSET(9) NUMBITS(1) [], // EL0 Virtual Counter Enable
        EL0PCTEN OFFSET(10) NUMBITS(1) [], // EL0 Physical Counter Enable
        EL0PTEN  OFFSET(11) NUMBITS(1) [], // EL0 Physical Timer Enable
        EL0VTEN  OFFSET(12) NUMBITS(1) [], // EL0 Virtual Timer Enable
        ECV      OFFSET(13) NUMBITS(1) [], // Enhanced Counter Virtualization
        CNTSC    OFFSET(14) NUMBITS(1) [], // Counter Scale
    ],
    CNTKCTL_EL1 [
        EL0PTEN OFFSET(0) NUMBITS(1) [],
        EL0VTEN OFFSET(1) NUMBITS(1) [],
        EL0PCTEN OFFSET(2) NUMBITS(1) [],
        EL0VCTEN OFFSET(3) NUMBITS(1) [],
        EVNTEN   OFFSET(4) NUMBITS(1) [],
        EVNTI    OFFSET(5) NUMBITS(4) [],
        EL1PCEN  OFFSET(9) NUMBITS(1) [],
        EL1PCTEN OFFSET(10) NUMBITS(1) [],
    ],
];

// ===== System Register Access Functions =====
// These use inline assembly for MRS/MSR instructions

/// Read SCTLR_EL1
#[inline]
pub fn sctlr_el1_read() -> u64 {
    let val: u64;
    unsafe { core::arch::asm!("mrs {}, sctlr_el1", out(reg) val) };
    val
}

/// Write SCTLR_EL1
#[inline]
pub fn sctlr_el1_write(val: u64) {
    unsafe { core::arch::asm!("msr sctlr_el1, {}", in(reg) val) };
}

/// Read HCR_EL2
#[inline]
pub fn hcr_el2_read() -> u64 {
    let val: u64;
    unsafe { core::arch::asm!("mrs {}, hcr_el2", out(reg) val) };
    val
}

/// Write HCR_EL2
#[inline]
pub fn hcr_el2_write(val: u64) {
    unsafe { core::arch::asm!("msr hcr_el2, {}", in(reg) val) };
}

/// Read TCR_EL1
#[inline]
pub fn tcr_el1_read() -> u64 {
    let val: u64;
    unsafe { core::arch::asm!("mrs {}, tcr_el1", out(reg) val) };
    val
}

/// Write TCR_EL1
#[inline]
pub fn tcr_el1_write(val: u64) {
    unsafe { core::arch::asm!("msr tcr_el1, {}", in(reg) val) };
}

/// Read TTBR0_EL1
#[inline]
pub fn ttbr0_el1_read() -> u64 {
    let val: u64;
    unsafe { core::arch::asm!("mrs {}, ttbr0_el1", out(reg) val) };
    val
}

/// Write TTBR0_EL1
#[inline]
pub fn ttbr0_el1_write(val: u64) {
    unsafe { core::arch::asm!("msr ttbr0_el1, {}", in(reg) val) };
}

/// Read TTBR1_EL1
#[inline]
pub fn ttbr1_el1_read() -> u64 {
    let val: u64;
    unsafe { core::arch::asm!("mrs {}, ttbr1_el1", out(reg) val) };
    val
}

/// Write TTBR1_EL1
#[inline]
pub fn ttbr1_el1_write(val: u64) {
    unsafe { core::arch::asm!("msr ttbr1_el1, {}", in(reg) val) };
}

/// Read MAIR_EL1
#[inline]
pub fn mair_el1_read() -> u64 {
    let val: u64;
    unsafe { core::arch::asm!("mrs {}, mair_el1", out(reg) val) };
    val
}

/// Write MAIR_EL1
#[inline]
pub fn mair_el1_write(val: u64) {
    unsafe { core::arch::asm!("msr mair_el1, {}", in(reg) val) };
}

/// Read ESR_EL1
#[inline]
pub fn esr_el1_read() -> u64 {
    let val: u64;
    unsafe { core::arch::asm!("mrs {}, esr_el1", out(reg) val) };
    val
}

/// Read FAR_EL1
#[inline]
pub fn far_el1_read() -> u64 {
    let val: u64;
    unsafe { core::arch::asm!("mrs {}, far_el1", out(reg) val) };
    val
}

/// Read VBAR_EL1
#[inline]
pub fn vbar_el1_read() -> u64 {
    let val: u64;
    unsafe { core::arch::asm!("mrs {}, vbar_el1", out(reg) val) };
    val
}

/// Write VBAR_EL1
#[inline]
pub fn vbar_el1_write(val: u64) {
    unsafe { core::arch::asm!("msr vbar_el1, {}", in(reg) val) };
}

/// Read SP_EL0
#[inline]
pub fn sp_el0_read() -> u64 {
    let val: u64;
    unsafe { core::arch::asm!("mrs {}, sp_el0", out(reg) val) };
    val
}

/// Write SP_EL0
#[inline]
pub fn sp_el0_write(val: u64) {
    unsafe { core::arch::asm!("msr sp_el0, {}", in(reg) val) };
}

/// Read SP_EL1
#[inline]
pub fn sp_el1_read() -> u64 {
    let val: u64;
    unsafe { core::arch::asm!("mrs {}, sp_el1", out(reg) val) };
    val
}

/// Write SP_EL1
#[inline]
pub fn sp_el1_write(val: u64) {
    unsafe { core::arch::asm!("msr sp_el1, {}", in(reg) val) };
}

/// Read ELR_EL1
#[inline]
pub fn elr_el1_read() -> u64 {
    let val: u64;
    unsafe { core::arch::asm!("mrs {}, elr_el1", out(reg) val) };
    val
}

/// Write ELR_EL1
#[inline]
pub fn elr_el1_write(val: u64) {
    unsafe { core::arch::asm!("msr elr_el1, {}", in(reg) val) };
}

/// Read SPSR_EL1
#[inline]
pub fn spsr_el1_read() -> u64 {
    let val: u64;
    unsafe { core::arch::asm!("mrs {}, spsr_el1", out(reg) val) };
    val
}

/// Write SPSR_EL1
#[inline]
pub fn spsr_el1_write(val: u64) {
    unsafe { core::arch::asm!("msr spsr_el1, {}", in(reg) val) };
}

/// Read CurrentEL
#[inline]
pub fn current_el_read() -> u64 {
    let val: u64;
    unsafe { core::arch::asm!("mrs {}, currentel", out(reg) val) };
    val
}

/// Read MPIDR_EL1
#[inline]
pub fn mpidr_el1_read() -> u64 {
    let val: u64;
    unsafe { core::arch::asm!("mrs {}, mpidr_el1", out(reg) val) };
    val
}

/// Read CPACR_EL1
#[inline]
pub fn cpacr_el1_read() -> u64 {
    let val: u64;
    unsafe { core::arch::asm!("mrs {}, cpacr_el1", out(reg) val) };
    val
}

/// Write CPACR_EL1
#[inline]
pub fn cpacr_el1_write(val: u64) {
    unsafe { core::arch::asm!("msr cpacr_el1, {}", in(reg) val) };
}

/// Read CPTR_EL2
#[inline]
pub fn cptr_el2_read() -> u64 {
    let val: u64;
    unsafe { core::arch::asm!("mrs {}, cptr_el2", out(reg) val) };
    val
}

/// Write CPTR_EL2
#[inline]
pub fn cptr_el2_write(val: u64) {
    unsafe { core::arch::asm!("msr cptr_el2, {}", in(reg) val) };
}

// ===== GIC System Register Access =====

/// Read ICC_SRE_EL1
#[inline]
pub fn icc_sre_el1_read() -> u32 {
    let val: u32;
    unsafe { core::arch::asm!("mrs {}, icc_sre_el1", out(reg) val) };
    val
}

/// Write ICC_SRE_EL1
#[inline]
pub fn icc_sre_el1_write(val: u32) {
    unsafe { core::arch::asm!("msr icc_sre_el1, {}", in(reg) val) };
}

/// Read ICC_CTLR_EL1
#[inline]
pub fn icc_ctlr_el1_read() -> u32 {
    let val: u32;
    unsafe { core::arch::asm!("mrs {}, icc_ctlr_el1", out(reg) val) };
    val
}

/// Write ICC_CTLR_EL1
#[inline]
pub fn icc_ctlr_el1_write(val: u32) {
    unsafe { core::arch::asm!("msr icc_ctlr_el1, {}", in(reg) val) };
}

/// Read ICC_PMR_EL1
#[inline]
pub fn icc_pmr_el1_read() -> u32 {
    let val: u32;
    unsafe { core::arch::asm!("mrs {}, icc_pmr_el1", out(reg) val) };
    val
}

/// Write ICC_PMR_EL1
#[inline]
pub fn icc_pmr_el1_write(val: u32) {
    unsafe { core::arch::asm!("msr icc_pmr_el1, {}", in(reg) val) };
}

/// Read ICC_IAR1_EL1 (Interrupt Acknowledge Register)
#[inline]
pub fn icc_iar1_el1_read() -> u32 {
    let val: u32;
    unsafe { core::arch::asm!("mrs {}, icc_iar1_el1", out(reg) val) };
    val
}

/// Write ICC_EOIR1_EL1 (End of Interrupt Register)
#[inline]
pub fn icc_eoir1_el1_write(val: u32) {
    unsafe { core::arch::asm!("msr icc_eoir1_el1, {}", in(reg) val) };
}

/// Write ICC_DIR_EL1 (Deactivate Interrupt Register)
#[inline]
pub fn icc_dir_el1_write(val: u32) {
    unsafe { core::arch::asm!("msr icc_dir_el1, {}", in(reg) val) };
}

/// Read ICC_RPR_EL1 (Running Priority Register)
#[inline]
pub fn icc_rpr_el1_read() -> u32 {
    let val: u32;
    unsafe { core::arch::asm!("mrs {}, icc_rpr_el1", out(reg) val) };
    val
}

// ===== Generic Timer System Register Access =====

/// Read CNTFRQ_EL0
#[inline]
pub fn cntfrq_el0_read() -> u64 {
    let val: u64;
    unsafe { core::arch::asm!("mrs {}, cntfrq_el0", out(reg) val) };
    val
}

/// Write CNTFRQ_EL0
#[inline]
pub fn cntfrq_el0_write(val: u64) {
    unsafe { core::arch::asm!("msr cntfrq_el0, {}", in(reg) val) };
}

/// Read CNTVCT_EL0 (Virtual Counter)
#[inline]
pub fn cntvct_el0_read() -> u64 {
    let val: u64;
    unsafe { core::arch::asm!("mrs {}, cntvct_el0", out(reg) val) };
    val
}

/// Read CNTPCT_EL0 (Physical Counter)
#[inline]
pub fn cntpct_el0_read() -> u64 {
    let val: u64;
    unsafe { core::arch::asm!("mrs {}, cntpct_el0", out(reg) val) };
    val
}

/// Read CNTP_TVAL_EL0
#[inline]
pub fn cntp_tval_el0_read() -> u64 {
    let val: u64;
    unsafe { core::arch::asm!("mrs {}, cntp_tval_el0", out(reg) val) };
    val
}

/// Write CNTP_TVAL_EL0
#[inline]
pub fn cntp_tval_el0_write(val: u64) {
    unsafe { core::arch::asm!("msr cntp_tval_el0, {}", in(reg) val) };
}

/// Read CNTP_CTL_EL0
#[inline]
pub fn cntp_ctl_el0_read() -> u64 {
    let val: u64;
    unsafe { core::arch::asm!("mrs {}, cntp_ctl_el0", out(reg) val) };
    val
}

/// Write CNTP_CTL_EL0
#[inline]
pub fn cntp_ctl_el0_write(val: u64) {
    unsafe { core::arch::asm!("msr cntp_ctl_el0, {}", in(reg) val) };
}

/// Read CNTV_TVAL_EL0
#[inline]
pub fn cntv_tval_el0_read() -> u64 {
    let val: u64;
    unsafe { core::arch::asm!("mrs {}, cntv_tval_el0", out(reg) val) };
    val
}

/// Write CNTV_TVAL_EL0
#[inline]
pub fn cntv_tval_el0_write(val: u64) {
    unsafe { core::arch::asm!("msr cntv_tval_el0, {}", in(reg) val) };
}

/// Read CNTV_CTL_EL0
#[inline]
pub fn cntv_ctl_el0_read() -> u64 {
    let val: u64;
    unsafe { core::arch::asm!("mrs {}, cntv_ctl_el0", out(reg) val) };
    val
}

/// Write CNTV_CTL_EL0
#[inline]
pub fn cntv_ctl_el0_write(val: u64) {
    unsafe { core::arch::asm!("msr cntv_ctl_el0, {}", in(reg) val) };
}

/// Read CNTHCTL_EL2
#[inline]
pub fn cnthctl_el2_read() -> u64 {
    let val: u64;
    unsafe { core::arch::asm!("mrs {}, cnthctl_el2", out(reg) val) };
    val
}

/// Write CNTHCTL_EL2
#[inline]
pub fn cnthctl_el2_write(val: u64) {
    unsafe { core::arch::asm!("msr cnthctl_el2, {}", in(reg) val) };
}

/// Read CNTKCTL_EL1
#[inline]
pub fn cntkctl_el1_read() -> u64 {
    let val: u64;
    unsafe { core::arch::asm!("mrs {}, cntkctl_el1", out(reg) val) };
    val
}

/// Write CNTKCTL_EL1
#[inline]
pub fn cntkctl_el1_write(val: u64) {
    unsafe { core::arch::asm!("msr cntkctl_el1, {}", in(reg) val) };
}

// ===== SM6225 Specific Register Offsets =====

pub mod sm6225 {
    /// GCC (Global Clock Controller) base from the SM6225 device tree.
    pub const GCC_BASE: u64 = 0x0140_0000;

    /// GCC Register Offsets (from Linux drivers/clk/qcom/gcc-sm6225.c)
    pub mod gcc {
        pub const CLK_ROOT: u64 = 0x0000;
        pub const CLK_CBCR: u64 = 0x1000;
        pub const CLK_RCGR: u64 = 0x2000;
        pub const CLK_CMD_RCGR: u64 = 0x3000;
        pub const CLK_MND: u64 = 0x4000;
        pub const CLK_DIV: u64 = 0x5000;
        pub const CLK_PRE_DIV: u64 = 0x6000;
        pub const CLK_INVERTER: u64 = 0x7000;
        pub const CLK_VOTER: u64 = 0x8000;
        pub const CLK_BRANCH: u64 = 0x9000;
        pub const CLK_RESET: u64 = 0xA000;
    }

    /// PDC (Power Domain Controller) base
    pub const PDC_BASE: u64 = 0x0808_0000;

    /// TLMM (GPIO) base
    pub const TLMM_BASE: u64 = 0x0A00_0000;

    /// GIC Distributor base
    pub const GICD_BASE: u64 = 0x080A_0000;

    /// GIC Redistributor base
    pub const GICR_BASE: u64 = 0x080B_0000;

    /// GIC CPU Interface base
    pub const GICC_BASE: u64 = 0x080C_0000;

    /// UFS base
    pub const UFS_BASE: u64 = 0x0980_0000;

    /// SM6225 GPU clock controller; GPU/GMU/SMMU are separate.
    pub const GPUCC_BASE: u64 = 0x0599_0000;

    /// SM6225 MDSS, DPU 6.10 and VBIF bases from the Topaz device tree.
    pub const MDSS_BASE: u64 = 0x05e0_0000;
    pub const DPU_BASE: u64 = 0x05e0_1000;
    pub const DPU_VBIF_BASE: u64 = 0x05eb_0000;

    /// I2C QUP bases
    pub const QUP_BASE: u64 = 0x0A80_0000;

    /// RPMh (Resource Power Manager) base
    pub const RPMH_BASE: u64 = 0x0808_0000;

    /// SPMI base
    pub const SPMI_BASE: u64 = 0x0A08_0000;

    /// TCSR (Top-level Control/Status Register) base
    pub const TCSR_BASE: u64 = 0x0804_0000;

    /// BOOT_CONFIG register
    pub const BOOT_CONFIG: u64 = 0x0804_0100;
}

/// Memory Map for SM6225
pub mod mmio {
    use core::ptr::NonNull;

    #[inline]
    pub fn read32(addr: u64) -> u32 {
        unsafe { core::ptr::read_volatile(addr as *const u32) }
    }

    #[inline]
    pub fn write32(addr: u64, val: u32) {
        unsafe { core::ptr::write_volatile(addr as *mut u32, val) }
    }

    #[inline]
    pub fn read64(addr: u64) -> u64 {
        unsafe { core::ptr::read_volatile(addr as *const u64) }
    }

    #[inline]
    pub unsafe fn write64(addr: u64, val: u64) {
        core::ptr::write_volatile(addr as *mut u64, val)
    }

    #[inline]
    pub fn modify32(addr: u64, clear: u32, set: u32) {
        let val = read32(addr);
        write32(addr, (val & !clear) | set);
    }
}