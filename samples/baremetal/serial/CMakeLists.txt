# The agent with no operating system on the STM32L476 Discovery kit, taking flag sets from
# IoF over the serial link (IOF-146, IOF-148, IOF-150). The README says how to run it. The
# chip struct, its store, the HAL settings, the linker script and the toolchain file are
# the FreeRTOS example's.
#
#   cmake -GNinja -S samples/baremetal/serial -B build \
#     -DCMAKE_TOOLCHAIN_FILE=$PWD/agent/ports/freertos/examples/stm32l476/toolchain.cmake \
#     [-DIOF_ARM_PREFIX=arm-none-eabi-]
#
# ST's HAL, ST's device files, Arm's CMSIS core, Mbed TLS and zcbor are downloaded, each
# pinned.
cmake_minimum_required(VERSION 3.16)
project(iof_baremetal_serial C ASM)

set(CMAKE_C_STANDARD 99)
set(CMAKE_C_EXTENSIONS ON)
set(iof_root ${CMAKE_CURRENT_LIST_DIR}/../../..)
set(chip ${iof_root}/agent/ports/freertos/examples/stm32l476)

include(${chip}/vendor.cmake)
include(${iof_root}/agent/zcbor.cmake)
include(${iof_root}/agent/core/sources.cmake)
include(${iof_root}/agent/core/iof_flags.cmake)
include(${CMAKE_CURRENT_LIST_DIR}/mbedtls.cmake)
target_compile_options(sample_verify PRIVATE -Os)

# The firmware names its flags and sets the agent's sizes and its limit on time without
# server contact; IoF supplies none of them.
set(iof_settings
  IOF_CONTACT_LIMIT_S=3600 IOF_CONTACT_SAVE_S=600
  IOF_SET_SLOT_SIZE=1024 IOF_SET_PIECE_SIZE=256 IOF_RECEIVE_BUFFER_SIZE=1024
  IOF_BAREMETAL_TICK_S=1 IOF_SERIAL_REPORT_SIZE=512)

# ST's code is not the agent's, and builds without -Werror and its warnings.
add_library(vendor STATIC ${stm32_sources})
target_include_directories(vendor PUBLIC ${chip}/src ${stm32_includes})
target_compile_definitions(vendor PUBLIC STM32L476xx USE_HAL_DRIVER)
target_compile_options(vendor PRIVATE -w -Os -ffunction-sections -fdata-sections)

add_executable(app
  src/main.c
  ${IOF_CORE_SOURCES}
  ${iof_root}/agent/ports/chip/src/chip.c
  ${iof_root}/agent/ports/baremetal/src/baremetal.c
  ${iof_root}/agent/examples/serial/src/serial_frame.c
  ${iof_root}/agent/examples/serial/baremetal/serial.c
  ${chip}/src/chip_stm32l476.c ${chip}/src/store_log.c
  ${stm32_startup})
target_include_directories(app PRIVATE
  src
  ${iof_root}/agent/core/include ${iof_root}/agent/ports/chip/include
  ${iof_root}/agent/ports/baremetal/include ${iof_root}/agent/ports/chip/src
  ${iof_root}/agent/examples/serial/include ${iof_root}/agent/examples/serial/baremetal)
target_compile_definitions(app PRIVATE ${iof_settings})
# The flags are the files of flags/.
iof_declare_flags(app ${CMAKE_CURRENT_LIST_DIR}/flags)
target_compile_options(app PRIVATE -Wall -Wextra -Werror -Os -g -ffunction-sections
  -fdata-sections)
target_link_libraries(app PRIVATE sample_verify vendor zcbor
  -T${chip}/STM32L476XG.ld -specs=nano.specs -specs=nosys.specs
  -Wl,--gc-sections -Wl,-Map=app.map)
set_target_properties(app PROPERTIES SUFFIX .elf)
