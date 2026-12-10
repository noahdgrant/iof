/* The STM32L476VG: 1 MB of flash, of which the agent's store takes the last 64 KB
 * (src/platform.rs), and 96 KB of SRAM1. */
MEMORY
{
  FLASH : ORIGIN = 0x08000000, LENGTH = 960K
  RAM   : ORIGIN = 0x20000000, LENGTH = 96K
}
