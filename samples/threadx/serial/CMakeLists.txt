# The agent on ThreadX on the STM32L476 Discovery kit, taking flag sets from IoF over the
# serial link (IOF-146, IOF-147, IOF-150). The README says how to run it. The chip struct,
# its store, the linker script, the toolchain file and the signature check are
# agent/ports/chip/examples, and the kernel's start-up is the ThreadX crash test's.
#
#   cmake -GNinja -S samples/threadx/serial -B build \
#     -DCMAKE_TOOLCHAIN_FILE=$PWD/agent/ports/chip/examples/stm32l476/toolchain.cmake \
#     [-DIOF_ARM_PREFIX=arm-none-eabi-]
#
# ThreadX, ST's HAL, ST's device files, Arm's CMSIS core, Mbed TLS and zcbor are
# downloaded, each pinned.
cmake_minimum_required(VERSION 3.16)
project(iof_threadx_serial C ASM)

set(CMAKE_C_STANDARD 99)
set(CMAKE_C_EXTENSIONS ON)
set(iof_root ${CMAKE_CURRENT_LIST_DIR}/../../..)
set(chip ${iof_root}/agent/ports/chip/examples/stm32l476)

include(${iof_root}/agent/ports/threadx/kernel.cmake)
include(${chip}/vendor.cmake)
FetchContent_MakeAvailable(threadx)
set(kernel ${threadx_SOURCE_DIR})
set(cortex ${kernel}/ports/cortex_m4/gnu)

include(${iof_root}/agent/zcbor.cmake)
include(${iof_root}/agent/core/sources.cmake)
include(${iof_root}/agent/core/iof_flags.cmake)
include(${iof_root}/agent/ports/chip/examples/p256m/p256m.cmake)
target_compile_options(p256m_verify PRIVATE -Os)

# The firmware names its flags and sets the agent's sizes and its limit on time without
# server contact; IoF supplies none of them.
set(iof_settings
  IOF_CONTACT_LIMIT_S=3600 IOF_CONTACT_SAVE_S=600
  IOF_SET_SLOT_SIZE=1024 IOF_SET_PIECE_SIZE=256 IOF_RECEIVE_BUFFER_SIZE=1024
  IOF_THREADX_THREAD_STACK_BYTES=6144 IOF_THREADX_TICK_S=1 IOF_THREADX_REPORT_SIZE=512
  IOF_SERIAL_THREAD_STACK_BYTES=4096 IOF_SERIAL_RX_QUEUE_BYTES=1024)

# The kernel and ST's code are not the agent's, and build without -Werror and its
# warnings. A tick is a millisecond, which the HAL counts by.
file(GLOB kernel_sources ${kernel}/common/src/*.c ${cortex}/src/*.S)
add_library(vendor STATIC ${kernel_sources} ${stm32_sources})
target_include_directories(vendor PUBLIC
  ${chip}/src ${kernel}/common/inc ${cortex}/inc ${stm32_includes})
target_compile_definitions(vendor PUBLIC STM32L476xx USE_HAL_DRIVER
  TX_TIMER_TICKS_PER_SECOND=1000 TX_ENABLE_STACK_CHECKING)
target_compile_options(vendor PRIVATE -w -Os -ffunction-sections -fdata-sections)

add_executable(app
  src/main.c
  ${IOF_CORE_SOURCES}
  ${iof_root}/agent/ports/chip/src/chip.c
  ${iof_root}/agent/ports/threadx/src/threadx_port.c
  ${iof_root}/agent/ports/threadx/src/threadx_transport.c
  ${iof_root}/agent/ports/threadx/src/threadx_serial.c
  ${iof_root}/agent/core/src/serial_frame.c
  ${chip}/src/chip_stm32l476.c ${chip}/src/store_log.c
  ${iof_root}/agent/ports/threadx/examples/stm32l476/src/tx_low_level.c
  ${stm32_startup})
target_include_directories(app PRIVATE
  src
  ${iof_root}/agent/core/include ${iof_root}/agent/ports/chip/include
  ${iof_root}/agent/ports/threadx/include ${iof_root}/agent/ports/chip/src)
target_compile_definitions(app PRIVATE ${iof_settings})
# The flags are the files of flags/.
iof_declare_flags(app ${CMAKE_CURRENT_LIST_DIR}/flags)
target_compile_options(app PRIVATE -Wall -Wextra -Werror -Os -g -ffunction-sections
  -fdata-sections)
target_link_libraries(app PRIVATE p256m_verify vendor zcbor
  -T${chip}/STM32L476XG.ld -specs=nano.specs -specs=nosys.specs
  -Wl,--gc-sections -Wl,-Map=app.map)
set_target_properties(app PROPERTIES SUFFIX .elf)
