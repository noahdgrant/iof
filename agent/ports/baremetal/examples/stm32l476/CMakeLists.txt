# The agent with no operating system on the STM32L476 Discovery kit (IOF-148; design:
# platforms v1.3): an example that runs it from a main loop, which is also the crash test
# application that scripts/test-board-crashes.sh runs on the board. The chip struct is
# the FreeRTOS example's, unchanged, with its store, its HAL settings, its linker script
# and its toolchain file.
#
#   cmake -GNinja -S agent/ports/baremetal/examples/stm32l476 -B build \
#     -DCMAKE_TOOLCHAIN_FILE=agent/ports/freertos/examples/stm32l476/toolchain.cmake \
#     [-DIOF_ARM_PREFIX=arm-none-eabi-]
#
# ST's HAL, ST's device files and Arm's CMSIS core are downloaded, each pinned.
cmake_minimum_required(VERSION 3.16)
project(iof_baremetal_stm32l476 C ASM)

set(CMAKE_C_STANDARD 99)
set(CMAKE_C_EXTENSIONS ON)
set(iof_root ${CMAKE_CURRENT_LIST_DIR}/../../../../..)
set(chip ${iof_root}/agent/ports/freertos/examples/stm32l476)

include(${chip}/vendor.cmake)

# The firmware names its flags and sets the agent's sizes; IoF supplies none of them. The
# flags are the crash tests' (tests/board-crash/src/app_flags.h).
include(${iof_root}/agent/zcbor.cmake)
include(${iof_root}/agent/core/sources.cmake)
set(iof_settings
  "IOF_FLAGS_HEADER=\"app_flags.h\"" IOF_CONTACT_LIMIT_NEVER
  IOF_SET_SLOT_SIZE=1024 IOF_SET_PIECE_SIZE=256 IOF_RECEIVE_BUFFER_SIZE=1024
  IOF_BAREMETAL_TICK_S=1)

# ST's code is not the agent's, and builds without -Werror and its warnings.
add_library(vendor STATIC ${stm32_sources})
target_include_directories(vendor PUBLIC ${chip}/src ${stm32_includes})
target_compile_definitions(vendor PUBLIC STM32L476xx USE_HAL_DRIVER)
target_compile_options(vendor PRIVATE -w -Os -ffunction-sections -fdata-sections)

add_executable(crash
  ${IOF_CORE_SOURCES}
  ${iof_root}/agent/ports/chip/src/chip.c
  ${iof_root}/agent/ports/baremetal/src/baremetal.c
  ${chip}/src/chip_stm32l476.c ${chip}/src/store_log.c
  src/crash_main.c
  ${stm32_startup})
target_include_directories(crash PRIVATE
  ${iof_root}/agent/core/include ${iof_root}/agent/ports/chip/include
  ${iof_root}/agent/ports/baremetal/include ${iof_root}/agent/ports/chip/src
  ${iof_root}/tests/board-crash/src)
target_compile_definitions(crash PRIVATE ${iof_settings})
target_compile_options(crash PRIVATE -Wall -Wextra -Werror -Os -g -ffunction-sections
  -fdata-sections)
target_link_libraries(crash PRIVATE vendor zcbor
  -T${chip}/STM32L476XG.ld -specs=nano.specs -specs=nosys.specs
  -Wl,--gc-sections -Wl,-Map=crash.map)
set_target_properties(crash PROPERTIES SUFFIX .elf)
