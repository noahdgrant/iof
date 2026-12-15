# A FreeRTOS firmware for the STM32L476 Discovery kit that checks in with IoF and lights an
# LED while a flag is on (README.md). It builds on the FreeRTOS port, the chip struct of
# agent/ports/chip/examples/stm32l476 and the serial example's transport.
#
#   cmake -GNinja -S samples/freertos/serial -B build-freertos \
#     -DCMAKE_TOOLCHAIN_FILE="$PWD/agent/ports/chip/examples/stm32l476/toolchain.cmake" \
#     -DIOF_OPERATOR_KEY="$PWD/operator-key.bin" [-DIOF_ARM_PREFIX=arm-none-eabi-]
#
# The kernel, ST's HAL and device files, Arm's CMSIS core, zcbor and Mbed TLS are
# downloaded, each pinned.
cmake_minimum_required(VERSION 3.16)
project(iof_sample_freertos_serial C ASM)

set(CMAKE_C_STANDARD 99)
set(CMAKE_C_EXTENSIONS ON)
set(iof_root ${CMAKE_CURRENT_LIST_DIR}/../../..)
set(chip ${iof_root}/agent/ports/chip/examples/stm32l476)

# The operator's public key, the 65 bytes of an uncompressed P-256 point, becomes a C
# initialiser. It has no default: a key anyone knows lets anyone sign flag sets.
if(NOT IOF_OPERATOR_KEY OR NOT EXISTS "${IOF_OPERATOR_KEY}")
  message(FATAL_ERROR "Set IOF_OPERATOR_KEY to the absolute path of the operator's public "
    "key, 65 bytes (samples/freertos/serial/README.md)")
endif()
set_property(DIRECTORY APPEND PROPERTY CMAKE_CONFIGURE_DEPENDS ${IOF_OPERATOR_KEY})
file(READ ${IOF_OPERATOR_KEY} hex HEX)
string(LENGTH "${hex}" digits)
if(NOT digits EQUAL 130 OR NOT hex MATCHES "^04")
  message(FATAL_ERROR "${IOF_OPERATOR_KEY} is not an uncompressed P-256 point: 65 bytes, "
    "the first 0x04 (samples/freertos/serial/README.md)")
endif()
string(REGEX REPLACE "([0-9a-f][0-9a-f])" "0x\\1," bytes "${hex}")
file(WRITE ${CMAKE_CURRENT_BINARY_DIR}/generated/operator_key.inc "${bytes}\n")

include(${iof_root}/agent/ports/freertos-common/kernel.cmake)
include(${chip}/vendor.cmake)
include(${iof_root}/agent/ports/chip/examples/p256m/p256m.cmake)
target_compile_options(p256m_verify PRIVATE -Os)
include(${iof_root}/agent/zcbor.cmake)
include(${iof_root}/agent/core/sources.cmake)
include(${iof_root}/agent/core/iof_flags.cmake)
FetchContent_MakeAvailable(freertos_kernel)
set(kernel ${freertos_kernel_SOURCE_DIR})

# The firmware names its flags and sets the agent's sizes and times; IoF supplies none of
# them. The connector's --max-payload-bytes covers IOF_FREERTOS_REPORT_SIZE.
set(iof_settings
  IOF_CONTACT_LIMIT_S=3600 IOF_CONTACT_SAVE_S=600
  IOF_SET_SLOT_SIZE=1024 IOF_SET_PIECE_SIZE=256 IOF_RECEIVE_BUFFER_SIZE=1024
  IOF_FREERTOS_TASK_STACK_WORDS=2048 IOF_FREERTOS_TICK_S=1 IOF_FREERTOS_REPORT_SIZE=512
  IOF_SERIAL_TASK_STACK_WORDS=1024 IOF_SERIAL_RX_QUEUE_BYTES=256)

# Code that is not IoF's builds without -Werror and its warnings.
add_library(vendor STATIC
  ${kernel}/tasks.c ${kernel}/queue.c ${kernel}/list.c ${kernel}/stream_buffer.c
  ${kernel}/portable/GCC/ARM_CM4F/port.c ${stm32_sources})
target_include_directories(vendor PUBLIC
  ${chip}/src ${iof_root}/agent/ports/freertos/examples/stm32l476/src
  ${kernel}/include ${kernel}/portable/GCC/ARM_CM4F ${stm32_includes})
target_compile_definitions(vendor PUBLIC STM32L476xx USE_HAL_DRIVER)
target_compile_options(vendor PRIVATE -w -Os -ffunction-sections -fdata-sections)

add_executable(sample
  src/main.c
  ${IOF_CORE_SOURCES}
  ${iof_root}/agent/ports/chip/src/chip.c
  ${iof_root}/agent/ports/freertos/src/freertos_port.c
  ${iof_root}/agent/ports/freertos-common/src/freertos_task.c
  ${iof_root}/agent/ports/freertos-common/src/freertos_serial.c
  ${iof_root}/agent/core/src/serial_frame.c
  ${chip}/src/chip_stm32l476.c ${chip}/src/store_log.c
  ${stm32_startup})
target_include_directories(sample PRIVATE
  src ${CMAKE_CURRENT_BINARY_DIR}/generated
  ${iof_root}/agent/core/include ${iof_root}/agent/ports/chip/include
  ${iof_root}/agent/ports/chip/src ${iof_root}/agent/ports/freertos/include
  ${iof_root}/agent/ports/freertos-common/include)
target_compile_definitions(sample PRIVATE ${iof_settings})
# The flags are the files of flags/.
iof_declare_flags(sample ${CMAKE_CURRENT_LIST_DIR}/flags)
target_compile_options(sample PRIVATE -Wall -Wextra -Werror -Os -g -ffunction-sections
  -fdata-sections)
# The linker script keeps the image to the first flash bank: the agent's store is in the
# second.
target_link_libraries(sample PRIVATE p256m_verify vendor zcbor
  -T${chip}/STM32L476XG.ld -specs=nano.specs -specs=nosys.specs
  -Wl,--gc-sections -Wl,-Map=sample.map)
set_target_properties(sample PROPERTIES SUFFIX .elf)
