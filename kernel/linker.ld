/*
 * Nox Kernel Linker Script - ARM64
 * Supports both QEMU virt and SM6225 (Topaz)
 */

OUTPUT_ARCH(aarch64)
ENTRY(_start)

/* Force inclusion of test symbols */
EXTERN(test_rust_call)
EXTERN(rust_test_function)
EXTERN(kernel_init_wrapper)

SECTIONS
{
    /* Kernel base address - QEMU virt loads at 0x40000000, SM6225 at 0x80000000 */
    . = 0x80000000;  /* SM6225 physical base */

    .text : ALIGN(4K)
    {
        *(.text._start)
        *(.text.boot)
        *(.text .text.*)
        KEEP(*(.text.test_rust))
        KEEP(*(.text.kernel_init_wrapper))
        *(.rodata .rodata.*)
        *(.got)
        *(.eh_frame)
    }

    .data : ALIGN(4K)
    {
        *(.data .data.*)
        __bss_start = .;
        *(.bss .bss.*)
        *(COMMON)
        __bss_end = .;
    }

    /* Kernel heap */
    .heap : ALIGN(4K)
    {
        __heap_start = .;
        . = . + 64M;
        __heap_end = .;
    }

    /* Kernel stacks (per-CPU) */
    .stacks : ALIGN(16K)
    {
        __stacks_start = .;
        . = . + 16K * 8;  /* 8 CPUs max */
        __stacks_end = .;
    }

    /* Page tables */
    .page_tables : ALIGN(4K)
    {
        __page_tables_start = .;
        . = . + 4M;
        __page_tables_end = .;
    }

    /* Device tree blob (loaded by bootloader) */
    .dtb : ALIGN(4K)
    {
        __dtb_start = .;
        *(.dtb)
        __dtb_end = .;
    }

    /DISCARD/ : { *(.comment) *(.note.*) }
}

PROVIDE(__kernel_start = 0x40000000);
PROVIDE(__kernel_end = .);