/* The nRF52833: 512 KB of flash, of which the agent's store takes the last 32 KB
 * (src/platform.rs), and 128 KB of RAM. The SoftDevice Controller is a library linked
 * into the firmware, so nothing is kept back for it. */
MEMORY
{
  FLASH : ORIGIN = 0x00000000, LENGTH = 480K
  RAM   : ORIGIN = 0x20000000, LENGTH = 128K
}
