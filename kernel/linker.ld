/* Linker script for x64 kernel */

OUTPUT_FORMAT(elf64-x86-64)
ENTRY(_start)

SECTIONS
{
    /* Kernel loaded at 1MB */
    . = 0x100000;
    
    .text : ALIGN(4096)
    {
        *(.text)
        *(.text.*)
    }
    
    .rodata : ALIGN(4096)
    {
        *(.rodata)
        *(.rodata.*)
    }
    
    .data : ALIGN(4096)
    {
        *(.data)
        *(.data.*)
    }
    
    .bss : ALIGN(4096)
    {
        __bss_start = .;
        *(.bss)
        *(.bss.*)
        *(COMMON)
        __bss_end = .;
    }
    
    /DISCARD/ :
    {
        *(.comment)
        *(.note.*)
        *(.eh_frame*)
    }
}
