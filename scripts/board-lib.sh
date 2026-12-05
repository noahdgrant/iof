# shellcheck shell=bash disable=SC2034,SC2154
# The rig of the hardware tests (docs/hardware-tests.md): the board, and how the Raspberry
# Pi it is plugged into flashes it and reads its console. Sourced by scripts/test-board.sh,
# scripts/test-board-crashes.sh and scripts/measure-board-signing.sh, which set pi to the
# Pi's ssh destination before calling these; scripts/check-zephyr.sh takes the board from
# here.

# The STM32L476 Discovery kit: a Cortex-M4F with no crypto accelerator.
board=stm32l476g_disco
# The board's console: the ST-Link's serial port on the Pi.
console=/dev/ttyACM0
# OpenOCD flashes it: st-flash 1.6.1, the one Raspberry Pi OS 11 has, fails on this chip.
openocd="openocd -f board/stm32l4discovery.cfg"

# board_remote_make: makes a new folder on the Pi and sets remote to it. Fails when the Pi
# cannot be reached.
board_remote_make() {
  remote="$(ssh "$pi" mktemp -d)"
}

# board_remote_remove: removes the folder board_remote_make made, if it made one.
board_remote_remove() {
  [ -z "${remote:-}" ] || ssh "$pi" "rm -rf '$remote'" || true
}

# board_console <log>: reads the board's console on the Pi into <log>, one line at a time
# and without carriage returns, in the background; $! is the local end of the reader.
board_console() {
  ssh "$pi" "stty -F $console 115200 raw -echo && exec stdbuf -oL cat $console" 2>&1 |
    stdbuf -oL tr -d '\r' >"$1" &
}

# board_console_stop: stops the console reader on the Pi. The pattern is anchored so it
# matches only the reader: one that matched the remote shell's own command line would
# kill that shell first.
board_console_stop() {
  ssh "$pi" "pkill -f '^cat $console'" || true
}

# board_flash <image on the Pi> <log>: flashes the board with the image and starts it.
board_flash() {
  ssh "$pi" "$openocd -c 'program $1 verify reset exit'" >"$2" 2>&1
}

# board_erase <log>: erases all of the board's flash, and with it the agent's flag store.
board_erase() {
  ssh "$pi" "$openocd -c 'init; reset halt; stm32l4x mass_erase 0; shutdown'" >"$1" 2>&1
}
