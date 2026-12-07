# The agent on ThreadX on the STM32L476 Discovery kit (IOF-147; design: platforms v1.2):
# the crash test application on it, which scripts/test-board-crashes.sh runs on the board.
# The chip struct is the FreeRTOS example's, unchanged, with its store, its HAL settings,
# its linker script and its toolchain file: a chip struct does not depend on the
# operating system.
#
#   cmake -GNinja -S agent/ports/threadx/examples/stm32l476 -B build \
#     -DCMAKE_TOOLCHAIN_FILE=agent/ports/freertos/examples/stm32l476/toolchain.cmake \
#     [-DIOF_ARM_PREFIX=arm-none-eabi-]
#
# ThreadX, ST's HAL, ST's device files and Arm's CMSIS core are downloaded, each pinned.
cmake_minimum_required(VERSION 3.16)
project(iof_threadx_stm32l476 C ASM)

set(CMAKE_C_STANDARD 99)
set(CMAKE_C_EXTENSIONS ON)
set(iof_root ${CMAKE_CURRENT_LIST_DIR}/../../../../..)
set(chip ${iof_root}/agent/ports/freertos/examples/stm32l476)

include(${iof_root}/agent/ports/threadx/kernel.cmake)
include(${chip}/vendor.cmake)
FetchContent_MakeAvailable(threadx)
set(kernel ${threadx_SOURCE_DIR})
set(cortex ${kernel}/ports/cortex_m4/gnu)

# The firmware names its flags and sets the agent's sizes; IoF supplies none of them. The
# flags are the crash tests' (tests/board-crash/src/app_flags.h).
include(${iof_root}/agent/zcbor.cmake)
include(${iof_root}/agent/core/sources.cmake)
set(iof_settings
  "IOF_FLAGS_HEADER=\"app_flags.h\"" IOF_CONTACT_LIMIT_NEVER
  IOF_SET_SLOT_SIZE=1024 IOF_SET_PIECE_SIZE=256 IOF_RECEIVE_BUFFER_SIZE=1024
  IOF_THREADX_THREAD_STACK_BYTES=4096 IOF_THREADX_TICK_S=1 IOF_THREADX_REPORT_SIZE=256)

# The kernel and ST's code are not the agent's, and build without -Werror and its
# warnings. A tick is a millisecond, which the HAL counts by.
file(GLOB kernel_sources ${kernel}/common/src/*.c ${cortex}/src/*.S)
add_library(vendor STATIC ${kernel_sources} ${stm32_sources})
target_include_directories(vendor PUBLIC
  ${chip}/src ${kernel}/common/inc ${cortex}/inc ${stm32_includes})
target_compile_definitions(vendor PUBLIC STM32L476xx USE_HAL_DRIVER
  TX_TIMER_TICKS_PER_SECOND=1000 TX_ENABLE_STACK_CHECKING)
target_compile_options(vendor PRIVATE -w -Os -ffunction-sections -fdata-sections)

add_executable(crash
  ${IOF_CORE_SOURCES}
  ${iof_root}/agent/ports/chip/src/chip.c
  ${iof_root}/agent/ports/threadx/src/threadx_port.c
  ${iof_root}/agent/ports/threadx/src/threadx_transport.c
  ${chip}/src/chip_stm32l476.c ${chip}/src/store_log.c
  src/crash_main.c src/tx_low_level.c
  ${stm32_startup})
target_include_directories(crash PRIVATE
  ${iof_root}/agent/core/include ${iof_root}/agent/ports/chip/include
  ${iof_root}/agent/ports/threadx/include ${iof_root}/agent/ports/chip/src
  ${iof_root}/tests/board-crash/src)
target_compile_definitions(crash PRIVATE ${iof_settings})
target_compile_options(crash PRIVATE -Wall -Wextra -Werror -Os -g -ffunction-sections
  -fdata-sections)
target_link_libraries(crash PRIVATE vendor zcbor
  -T${chip}/STM32L476XG.ld -specs=nano.specs -specs=nosys.specs
  -Wl,--gc-sections -Wl,-Map=crash.map)
set_target_properties(crash PROPERTIES SUFFIX .elf)
