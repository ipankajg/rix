/* Linker script for RIX kernel apps (non-usermode) */
/* These run in ring 0 and are loaded at 0x400000 */

ENTRY(_start)

SECTIONS
{
    . = 0x400000;
    
    __text_start = .;
    
    .text : {
        /* Force _start to be first */
        *(.text._start)
        *(.text)
        *(.text.*)
    }
    
    .rodata : {
        *(.rodata)
        *(.rodata.*)
    }
    
    .data : {
        *(.data)
        *(.data.*)
    }
    
    /* BSS must come last - objcopy will include space for it */
    .bss : {
        __bss_start = .;
        *(.bss)
        *(.bss.*)
        *(COMMON)
        __bss_end = .;
    }
    
    __end = .;
    
    /* Discard sections we don't need */
    /DISCARD/ : {
        *(.comment)
        *(.eh_frame)
        *(.note.*)
        *(.debug_*)
        *(.ARM.attributes)
    }
}
