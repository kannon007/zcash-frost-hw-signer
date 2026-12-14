/*
 * Linker memory layout for ARM MPS2-AN505 (Cortex-M33 Secure alias)
 * constrained to the exact STM32U585 internal Flash (2048 KiB) and
 * internal SRAM (786 KiB) limits so any budget overrun fails at link time.
 */
MEMORY
{
    FLASH : ORIGIN = 0x10000000, LENGTH = 2048K
    RAM   : ORIGIN = 0x38000000, LENGTH = 786K
}
