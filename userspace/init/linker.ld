OUTPUT_ARCH(aarch64)
ENTRY(_start)

PHDRS
{
    text PT_LOAD FLAGS(5); /* R-X: code and read-only data */
    data PT_LOAD FLAGS(6); /* RW-: mutable data and NOBITS back buffer */
    stack PT_GNU_STACK FLAGS(6);
}

SECTIONS
{
    . = 0x00400000;

    .text : ALIGN(4096)
    {
        KEEP(*(.text._start))
        *(.text .text.*)
    } :text

    .rodata : ALIGN(16)
    {
        *(.rodata .rodata.*)
        *(.got .got.plt)
    } :text

    .data : ALIGN(4096)
    {
        *(.data .data.*)
        . = ALIGN(16);
        __bss_start = .;
        *(.bss .bss.*)
        *(COMMON)
        . = ALIGN(16);
        __bss_end = .;
    } :data

    /DISCARD/ : { *(.comment) *(.note.*) *(.eh_frame*) }
}
