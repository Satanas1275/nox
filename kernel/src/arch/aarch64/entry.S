/*
 * Nox Kernel Entry Point - ARM64
 *
 * Contient le header "ARM64 Image" (64 octets) puis le code de boot.
 * Le bootloader (ABL / U-Boot / QEMU) saute sur _start (offset 0) en x0 = DTB.
 *
 * Assemblé avec :  aarch64-linux-gnu-as [--defsym SM6225=1]
 *   - SM6225=1 : debug visuel via le framebuffer du bootloader (0x5C000000)
 *   - sinon    : debug via UART PL011 de QEMU virt (0x09000000)
 */

.equ FB_BASE,   0x5c000000      /* framebuffer simple-fb laissé par ABL (1080x2400) */
.equ FB_STRIDE, 4320            /* octets par ligne (1080 * 4) */

/* STAGE n, couleur(0xAARRGGBB), caractère UART
 * SM6225 : carré 32x32 blanc à la n-ième position de la ligne y=16
 * QEMU   : écrit le caractère sur l'UART
 * Clobber : x11-x17 uniquement.
 */
.macro STAGE n, color, ch
.ifdef SM6225
    movz    x16, #0x5c00, lsl #16
    movz    x17, #(((16 * 4320) + ((16 + (\n * 48)) * 4)) & 0xffff)
    movk    x17, #((((16 * 4320) + ((16 + (\n * 48)) * 4)) >> 16) & 0xffff), lsl #16
    add     x16, x16, x17
    movz    w17, #((\color) & 0xffff)
    movk    w17, #(((\color) >> 16) & 0xffff), lsl #16
    mov     x15, #4320
    mov     x14, #32
9:  mov     x13, #32
    mov     x12, x16
8:  str     w17, [x12], #4
    subs    x13, x13, #1
    b.ne    8b
    bic     x11, x16, #63
    dc      civac, x11
    add     x11, x11, #64
    dc      civac, x11
    add     x11, x11, #64
    dc      civac, x11
    add     x16, x16, x15
    subs    x14, x14, #1
    b.ne    9b
    dsb     sy
.else
    mov     x16, #0x09000000
    mov     w17, #(\ch)
    strb    w17, [x16]
.endif
.endm

/* ===================== Header ARM64 Image ===================== */
.section ".text._start", "ax"
.global _start
_start:
    b       _entry                  /* code0 : saute le header -> 0x40 */
    .long   0                       /* code1 */
    .quad   0                       /* text_offset : 0 (le flag bit 3 = placement libre) */
    .quad   __image_size            /* taille image (fournie par le linker script) */
    .quad   0xa                     /* flags : little endian, pages 4K, placement physique libre */
    .quad   0                       /* res2 */
    .quad   0                       /* res3 */
    .quad   0                       /* res4 */
    .long   0x644d5241              /* magic "ARM\x64" */
    .long   0                       /* res5 */

/* ===================== Code de boot (offset 0x40) ===================== */
_entry:
    mov     x19, x0                 /* x19 = pointeur DTB (ou 0) */
    mrs     x21, mpidr_el1
    and     x21, x21, #0xff         /* x21 = CPU id */
    msr     daifset, #0xf           /* masque D, A, I, F */

    STAGE   0, 0xffffffff, 0x53     /* 'S' : on est entré dans le kernel */

    mrs     x0, CurrentEL
    lsr     x0, x0, #2
    cmp     x0, #1
    b.eq    el1_entry
    cmp     x0, #2
    b.eq    el2_to_el1

    /* EL3 ou EL0 : non supporté */
    STAGE   7, 0xff0000ff, 0x33
1:  wfe
    b       1b

/* ---- EL2 -> EL1 (certains bootloaders / QEMU virtualization=on) ---- */
el2_to_el1:
    mov     x0, #0x33ff             /* CPTR_EL2 : pas de trap FP/SIMD (bits RES1) */
    msr     cptr_el2, x0
    mrs     x0, cnthctl_el2
    orr     x0, x0, #3              /* EL1 accède au timer/compteur physique */
    msr     cnthctl_el2, x0
    msr     cntvoff_el2, xzr
    mov     x0, #(1 << 31)          /* HCR_EL2.RW = 1 : EL1 en AArch64 */
    msr     hcr_el2, x0
    movz    x0, #0x0800
    movk    x0, #0x30d0, lsl #16    /* SCTLR_EL1 = valeur reset sûre, MMU/caches off */
    msr     sctlr_el1, x0
    mov     x0, #0x3c5              /* SPSR_EL2 : DAIF masqués, EL1h */
    msr     spsr_el2, x0
    adr     x0, el1_entry
    msr     elr_el2, x0
    isb
    eret

/* ---- Suite en EL1 ---- */
el1_entry:
    STAGE   1, 0xffffffff, 0x31     /* '1' : EL1 atteint */

    adr     x0, vectors_el1
    msr     vbar_el1, x0

    /* ABL decompresses the image before branching here. Make every loaded byte
     * visible to instruction fetches, then discard any stale I-cache lines.
     * Without this, physical boots can fault on instructions that are valid in
     * the ELF even though QEMU (which has no stale bootloader I-cache) works. */
    adrp    x0, __image_start
    add     x0, x0, :lo12:__image_start
    bic     x0, x0, #63
    adrp    x1, __bss_end
    add     x1, x1, :lo12:__bss_end
1:  dc      cvac, x0
    add     x0, x0, #64
    cmp     x0, x1
    b.lo    1b
    dsb     sy
    ic      iallu
    dsb     sy
    isb

    mov     x0, #0x300000           /* CPACR_EL1.FPEN = 0b11 */
    msr     cpacr_el1, x0
    isb

    /* MMU + D-cache + I-cache off (l'idéal : déjà le cas au boot) */
    mrs     x0, sctlr_el1
    bic     x0, x0, #(1 << 0)
    bic     x0, x0, #(1 << 2)
    bic     x0, x0, #(1 << 12)
    msr     sctlr_el1, x0
    isb

    STAGE   2, 0xffffffff, 0x32     /* '2' : vecteurs + FP/SIMD + MMU off */

    /* Pile boot CPU (adressage PC-relatif : indépendant de l'adresse de chargement) */
    adrp    x0, __stacks_end
    add     x0, x0, :lo12:__stacks_end
    mov     sp, x0

    STAGE   3, 0xffffffff, 0x33     /* '3' : pile OK */

    /* Zero BSS */
    adrp    x0, __bss_start
    add     x0, x0, :lo12:__bss_start
    adrp    x1, __bss_end
    add     x1, x1, :lo12:__bss_end
bss_clear_loop:
    cmp     x0, x1
    b.hs    bss_clear_done
    str     xzr, [x0], #8
    b       bss_clear_loop
bss_clear_done:

    STAGE   4, 0xffffffff, 0x34     /* '4' : BSS nettoyé */

    mov     x0, x19                 /* arg0 = DTB */
    mov     x1, x21                 /* arg1 = CPU id */
    STAGE   5, 0xffffffff, 0x35     /* '5' : on appelle kernel_init */
    mov     x0, x19
    mov     x1, x21
    bl      kernel_init

    STAGE   6, 0xff0000ff, 0x52     /* 'R' : kernel_init est revenu (ne devrait pas) */
1:  wfe
    b       1b

/* ===================== Dump de registres sur le framebuffer =====================
 * dbg_draw(x0 = pointeur sur tableau de u64, x1 = nombre de valeurs)
 * Fond magenta, une ligne par valeur, 64 carrés (MSB à gauche), blanc = 1, noir = 0,
 * léger espace tous les 4 bits (= 1 chiffre hexa). Leaf, sans pile. Clobber x0-x17.
 */
.global dbg_draw
dbg_draw:
    mov     x9, x0
    mov     x10, x1
    movz    x0, #0x5c00, lsl #16
    movz    x1, #0x3c, lsl #16      /* 0xF00000 / 4 pixels */
    movz    w2, #0x00ff
    movk    w2, #0xffff, lsl #16    /* 0xffff00ff : magenta (identique RGB/BGR) */
.Lbg:
    str     w2, [x0], #4
    subs    x1, x1, #1
    b.ne    .Lbg
    mov     x11, #0                 /* ligne */
.Lrow:
    ldr     x12, [x9, x11, lsl #3]  /* valeur */
    mov     x13, #120
    mul     x13, x11, x13
    add     x13, x13, #40           /* y */
    mov     x14, #0                 /* index de bit (0 = MSB) */
.Lbit:
    mov     x15, #63
    sub     x15, x15, x14
    lsr     x15, x12, x15
    and     x15, x15, #1
    movz    w16, #0xff00, lsl #16   /* noir */
    movn    w17, #0                 /* blanc */
    cmp     x15, #0
    csel    w16, w17, w16, ne
    mov     x15, #14
    mul     x15, x14, x15
    lsr     x17, x14, #2
    mov     x2, #6
    mul     x17, x17, x2
    add     x15, x15, x17
    add     x15, x15, #8            /* x en pixels */
    movz    x0, #0x5c00, lsl #16
    mov     x1, #4320
    mul     x2, x13, x1
    add     x0, x0, x2
    add     x0, x0, x15, lsl #2
    mov     x3, #60                 /* hauteur */
.Lsq_row:
    mov     x4, #10                 /* largeur */
    mov     x5, x0
.Lsq_col:
    str     w16, [x5], #4
    subs    x4, x4, #1
    b.ne    .Lsq_col
    add     x0, x0, x1
    subs    x3, x3, #1
    b.ne    .Lsq_row
    add     x14, x14, #1
    cmp     x14, #64
    b.ne    .Lbit
    add     x11, x11, #1
    cmp     x11, x10
    b.ne    .Lrow
    /* flush du framebuffer (au cas où les écritures seraient cacheables) */
    movz    x0, #0x5c00, lsl #16
    mov     x1, #0x3c000            /* 0xF00000 / 64 lignes de cache */
.Lflush:
    dc      civac, x0
    add     x0, x0, #64
    subs    x1, x1, #1
    b.ne    .Lflush
    dsb     sy
    ret

/* ===================== Exceptions EL1 ===================== */
.section ".bss.dbg", "aw", %nobits
.balign 16
dbg_buf:
    .skip   128

.section ".text.vectors", "ax"

/* fault_common : x18 = index du vecteur (0..15). Les cinq premières lignes
 * restent idx, ESR, ELR, FAR, SPSR. Viennent ensuite x0, SP, SCTLR, CPACR,
 * MIDR, CurrentEL et l'opcode 32 bits réellement présent à ELR (ou zéro). */
fault_common:
.ifdef SM6225
    mov     x9, x18
    mov     x18, x0
    mov     x17, sp
    mrs     x10, esr_el1
    mrs     x11, elr_el1
    mrs     x12, far_el1
    mrs     x13, spsr_el1
    mrs     x14, sctlr_el1
    mrs     x15, cpacr_el1
    mrs     x16, midr_el1
    mrs     x19, CurrentEL
    mov     x20, #0
    adrp    x0, __image_start
    add     x0, x0, :lo12:__image_start
    cmp     x11, x0
    b.lo    2f
    adrp    x0, __bss_end
    add     x0, x0, :lo12:__bss_end
    cmp     x11, x0
    b.hs    2f
    ldr     w20, [x11]
2:
    adrp    x0, dbg_buf
    add     x0, x0, :lo12:dbg_buf
    stp     x9, x10, [x0]
    stp     x11, x12, [x0, #16]
    stp     x13, x18, [x0, #32]
    stp     x17, x14, [x0, #48]
    stp     x15, x16, [x0, #64]
    stp     x19, x20, [x0, #80]
    mov     x1, #12
    bl      dbg_draw
.else
    mov     x16, #0x09000000
    mov     w17, #0x21              /* '!' */
    strb    w17, [x16]
.endif
1:  wfe
    b       1b

.macro VFAULT idx
    .balign 0x80
    mov     x18, #\idx
    b       fault_common
.endm

.macro VJUMP target
    .balign 0x80
    b       \target
.endm

.balign 0x800
.global vectors_el1
vectors_el1:
    /* Current EL, SP_EL0 */
    VFAULT  0                       /* sync   */
    VFAULT  1                       /* irq    */
    VFAULT  2                       /* fiq    */
    VFAULT  3                       /* serror */
    /* Current EL, SP_ELx  (cas normal du kernel en EL1h) */
.ifdef SM6225
    VFAULT  4
    VFAULT  5
.else
    VJUMP   el1_sync
    VJUMP   el1_irq
.endif
    VFAULT  6
    VFAULT  7
    /* Lower EL, AArch64 */
    VJUMP   el0_sync
    VFAULT  9
    VFAULT  10
    VFAULT  11
    /* Lower EL, AArch32 */
    VFAULT  12
    VFAULT  13
    VFAULT  14
    VFAULT  15
.balign 0x800

/* ---- Passage initial EL1h -> EL0t ---- */
.global enter_el0
.type enter_el0, %function
enter_el0:
    msr     elr_el1, x0
    msr     sp_el0, x1
    mov     x2, #0x3c0              /* EL0t, DAIF masqués */
    msr     spsr_el1, x2
    isb
    eret
.size enter_el0, . - enter_el0

/* ---- Exceptions synchrones depuis EL0 AArch64 ---- */
el0_sync:
    sub     sp, sp, #288
    stp     x0, x1, [sp, #0]
    stp     x2, x3, [sp, #16]
    stp     x4, x5, [sp, #32]
    stp     x6, x7, [sp, #48]
    stp     x8, x9, [sp, #64]
    stp     x10, x11, [sp, #80]
    stp     x12, x13, [sp, #96]
    stp     x14, x15, [sp, #112]
    stp     x16, x17, [sp, #128]
    stp     x18, x19, [sp, #144]
    stp     x20, x21, [sp, #160]
    stp     x22, x23, [sp, #176]
    stp     x24, x25, [sp, #192]
    stp     x26, x27, [sp, #208]
    stp     x28, x29, [sp, #224]
    str     x30, [sp, #240]

    mrs     x0, sp_el0
    mrs     x1, esr_el1
    mrs     x2, elr_el1
    mrs     x3, spsr_el1
    stp     x0, x1, [sp, #256]
    stp     x2, x3, [sp, #272]

    mov     x0, sp
    bl      rust_user_syscall

    ldp     x0, x1, [sp, #256]
    msr     sp_el0, x0
    ldp     x0, x1, [sp, #272]
    msr     elr_el1, x0
    msr     spsr_el1, x1

    ldp     x0, x1, [sp, #0]
    ldp     x2, x3, [sp, #16]
    ldp     x4, x5, [sp, #32]
    ldp     x6, x7, [sp, #48]
    ldp     x8, x9, [sp, #64]
    ldp     x10, x11, [sp, #80]
    ldp     x12, x13, [sp, #96]
    ldp     x14, x15, [sp, #112]
    ldp     x16, x17, [sp, #128]
    ldp     x18, x19, [sp, #144]
    ldp     x20, x21, [sp, #160]
    ldp     x22, x23, [sp, #176]
    ldp     x24, x25, [sp, #192]
    ldp     x26, x27, [sp, #208]
    ldp     x28, x29, [sp, #224]
    ldr     x30, [sp, #240]
    add     sp, sp, #288
    eret

/* ---- Handlers Rust (utilisés hors SM6225 tant que le debug visuel n'est pas nécessaire) ---- */
el1_sync:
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

    mrs x0, esr_el1
    mrs x1, elr_el1
    mrs x2, spsr_el1
    bl  rust_exception_handler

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

.extern rust_exception_handler
.extern rust_irq_handler
.extern kernel_init
