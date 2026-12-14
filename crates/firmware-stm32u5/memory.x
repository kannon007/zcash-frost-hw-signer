/*
 * Exact STM32U585VIT6 (LQFP100) internal memory map per ST DS13086:
 *   FLASH   : 2048 KiB internal Flash (0x0800_0000 .. 0x081F_FFFF)
 *   RAM     : 768 KiB contiguous SRAM1 (192K) + SRAM2 (64K) + SRAM3 (512K)
 *   SRAM4   : 16 KiB autonomous low-power SRAM4 (0x2800_0000 .. 0x2800_3FFF)
 *   BKPSRAM : 2 KiB battery/tamper-erased Backup SRAM (0x4003_6400 .. 0x4003_6BFF)
 *   Total internal SRAM = 768 + 16 + 2 = 786 KiB.
 */
MEMORY
{
    FLASH   : ORIGIN = 0x08000000, LENGTH = 2048K
    RAM     : ORIGIN = 0x20000000, LENGTH = 768K
    SRAM4   : ORIGIN = 0x28000000, LENGTH = 16K
    BKPSRAM : ORIGIN = 0x40036400, LENGTH = 2K
}
