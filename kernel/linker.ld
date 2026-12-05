/*
 * Nox Kernel Linker Script - ARM64
 *
 * KERNEL_BASE doit être l'adresse physique OÙ LE BOOTLOADER CHARGE L'IMAGE
 * (le code asm est position-independent, mais les pointeurs absolus de Rust
 *  - vtables, &str, fn pointers - non).
 * Surcharge possible :  aarch64-linux-gnu-ld --defsym=KERNEL_BASE=0x80000000 ...
 */

OUTPUT_ARCH(aarch64)
ENTRY(_start)

PHDRS
{
    text PT_LOAD FLAGS(5);
    data PT_LOAD FLAGS(6);
}

PROVIDE(KERNEL_BASE = 0x80000000);

SECTIONS
{
    . = KERNEL_BASE;
    __image_start = .;

    /* Le header ARM64 (.text._start) DOIT être au tout début de l'image */
    .text : ALIGN(4K)
    {
        KEEP(*(.text._start))
        *(.text.boot)
        *(.text .text.*)
        *(.rodata .rodata.*)
        *(.got .got.plt)
        *(.eh_frame)
    } :text
    __text_end = .;

    .data : ALIGN(4K)
    {
        *(.data .data.*)
        . = ALIGN(16);
        __bss_start = .;
        *(.bss .bss.*)
        *(COMMON)
        . = ALIGN(16);
        __bss_end = .;
    } :data

    /* Kernel heap (NOBITS : n'augmente pas le fichier) */
    .heap (NOLOAD) : ALIGN(4K)
    {
        __heap_start = .;
        . = . + 64M;
        __heap_end = .;
    } :data

    /* Piles par CPU */
    .stacks (NOLOAD) : ALIGN(16K)
    {
        __stacks_start = .;
        . = . + 16K * 8;
        __stacks_end = .;
    } :data

    /* Tables de pages */
    .page_tables (NOLOAD) : ALIGN(4K)
    {
        __page_tables_start = .;
        . = . + 4M;
        __page_tables_end = .;
    } :data

    /* Device tree blob (copié par le kernel si besoin) */
    .dtb (NOLOAD) : ALIGN(4K)
    {
        __dtb_start = .;
        *(.dtb)
        __dtb_end = .;
    } :data

    __image_end = .;

    /DISCARD/ : { *(.comment) *(.note.*) }
}

/* Taille d'image du header ARM64 (inclut heap/piles/tables : mémoire à réserver) */
__image_size = __image_end - __image_start;

PROVIDE(__kernel_start = __image_start);
PROVIDE(__kernel_end = __image_end);
