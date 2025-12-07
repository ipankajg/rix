/* Linker script for RIX apps */
/* Ensures all sections are properly laid out for flat binary */

ENTRY(_start)

SECTIONS
{
    . = 0x800000;
    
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
    
    /* Record the end for size calculation */
    _end = .;
    
    /* Discard unnecessary sections */
    /DISCARD/ : {
        *(.comment)
        *(.note*)
        *(.eh_frame*)
    }
}
