ENTRY(_start)
SECTIONS {
    . = 0x40080000;
    image_start = .;
    .text : { KEEP(*(.text.boot)) *(.text*) }
    .rodata ALIGN(4096) : { *(.rodata*) }
    .data ALIGN(4096) : { *(.data*) *(.got*) }
    .bss ALIGN(4096) (NOLOAD) : {
        bss_start = .;
        *(.bss*) *(COMMON)
        . = ALIGN(16);
        bss_end = .;
        . += 65536;
        stack_top = .;
    }
    /DISCARD/ : { *(.eh_frame*) }
}
