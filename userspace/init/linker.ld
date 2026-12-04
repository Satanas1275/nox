OUTPUT_ARCH(aarch64)
ENTRY(_start)

SECTIONS
{
    . = 0x00400000;

    .text : ALIGN(4096)
    {
        KEEP(*(.text._start))
        *(.text .text.*)
    }

    .rodata : ALIGN(16)
    {
        *(.rodata .rodata.*)
        *(.got .got.plt)
    }

    .data : ALIGN(4096)
    {
        *(.data .data.*)
        . = ALIGN(16);
        __bss_start = .;
        *(.bss .bss.*)
        *(COMMON)
        . = ALIGN(16);
        __bss_end = .;
    }

    /DISCARD/ : { *(.comment) *(.note.*) *(.eh_frame*) }
}
