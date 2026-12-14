# The firmware scripts/footprint.sh measures for the operating systems with a chip struct,
# on the STM32L476 (IOF-288): IOF_OS is baremetal, freertos or threadx. With IOF_AGENT off
# it starts the chip and the kernel and does nothing, and with it on it also runs the agent
# through that layer, with the example chip struct, its store and the example signature
# check. The difference is what the agent adds.
#
# IOF_TIME builds instead the program that times that signature check (IOF-289), for QEMU's
# mps2-an386, an emulated Cortex-M4. The check is the same under each operating system.
cmake_minimum_required(VERSION 3.16)
project(iof_footprint_chip C ASM)
set(CMAKE_C_STANDARD 99)
set(CMAKE_C_EXTENSIONS ON)
set(iof_root ${CMAKE_CURRENT_LIST_DIR}/../../..)
set(chip ${iof_root}/agent/ports/chip/examples/stm32l476)
set(IOF_OS baremetal CACHE STRING "baremetal, freertos or threadx")
option(IOF_AGENT "Build the firmware with the agent" OFF)
option(IOF_TIME "Build the signature timing program" OFF)
set(IOF_SLOT "" CACHE STRING "The agent's slot size, in bytes")

include(${iof_root}/agent/core/sources.cmake)
include(${iof_root}/agent/ports/chip/examples/p256m/p256m.cmake)
target_compile_options(p256m_verify PRIVATE -Os)

if(IOF_TIME)
  add_executable(app time.c)
  target_include_directories(app PRIVATE ../common)
  target_compile_options(app PRIVATE -Wall -Wextra -Werror -Os)
  target_link_libraries(app PRIVATE p256m_verify -T${CMAKE_CURRENT_LIST_DIR}/an386.ld
    -specs=nano.specs -specs=rdimon.specs -Wl,--gc-sections)
  set_target_properties(app PROPERTIES SUFFIX .elf)
  return()
endif()

include(${chip}/vendor.cmake)
set(sources main.c ${stm32_startup})
set(includes ${chip}/src ${stm32_includes} ../src)
set(kernel_sources)
if(IOF_OS STREQUAL "freertos")
  include(${iof_root}/agent/ports/freertos-common/kernel.cmake)
  FetchContent_MakeAvailable(freertos_kernel)
  set(kernel ${freertos_kernel_SOURCE_DIR})
  set(kernel_sources ${kernel}/tasks.c ${kernel}/queue.c ${kernel}/list.c
    ${kernel}/portable/GCC/ARM_CM4F/port.c)
  list(APPEND includes ${kernel}/include ${kernel}/portable/GCC/ARM_CM4F)
  list(APPEND includes ${iof_root}/agent/ports/freertos/examples/stm32l476/src)
  set(layer ${iof_root}/agent/ports/freertos/src/freertos_port.c)
  set(layer_include ${iof_root}/agent/ports/freertos/include)
elseif(IOF_OS STREQUAL "threadx")
  include(${iof_root}/agent/ports/threadx/kernel.cmake)
  FetchContent_MakeAvailable(threadx)
  set(cortex ${threadx_SOURCE_DIR}/ports/cortex_m4/gnu)
  file(GLOB kernel_sources ${threadx_SOURCE_DIR}/common/src/*.c ${cortex}/src/*.S)
  list(APPEND includes ${threadx_SOURCE_DIR}/common/inc ${cortex}/inc)
  list(APPEND sources ${iof_root}/agent/ports/threadx/examples/stm32l476/src/tx_low_level.c)
  set(layer ${iof_root}/agent/ports/threadx/src/threadx_port.c)
  set(layer_include ${iof_root}/agent/ports/threadx/include)
else()
  set(layer ${iof_root}/agent/ports/baremetal/src/baremetal.c)
  set(layer_include ${iof_root}/agent/ports/baremetal/include)
endif()
string(TOUPPER ${IOF_OS} os)
set(definitions STM32L476xx USE_HAL_DRIVER TX_TIMER_TICKS_PER_SECOND=1000 IOF_OS_${os})

add_library(vendor STATIC ${stm32_sources} ${kernel_sources})
target_include_directories(vendor PUBLIC ${includes})
target_compile_definitions(vendor PUBLIC ${definitions})
target_compile_options(vendor PRIVATE -w -Os -ffunction-sections -fdata-sections)

add_executable(app ${sources})
target_compile_options(app PRIVATE -Wall -Wextra -Werror -Os -ffunction-sections -fdata-sections)
target_link_libraries(app PRIVATE vendor -T${chip}/STM32L476XG.ld -specs=nano.specs
  -specs=nosys.specs -Wl,--gc-sections)
set_target_properties(app PROPERTIES SUFFIX .elf)
if(IOF_AGENT)
  include(${iof_root}/agent/zcbor.cmake)
  target_sources(app PRIVATE ${IOF_CORE_SOURCES} ${layer} ${iof_root}/agent/ports/chip/src/chip.c
    ${chip}/src/chip_stm32l476.c ${chip}/src/store_log.c)
  target_include_directories(app PRIVATE ${iof_root}/agent/core/include
    ${iof_root}/agent/ports/chip/include ${iof_root}/agent/ports/chip/src ${layer_include}
    ../common)
  target_compile_definitions(app PRIVATE IOF_AGENT "IOF_FLAGS_HEADER=\"app_flags.h\""
    IOF_CONTACT_LIMIT_S=3600 IOF_CONTACT_SAVE_S=600 IOF_SET_SLOT_SIZE=${IOF_SLOT}
    IOF_SET_PIECE_SIZE=256 IOF_RECEIVE_BUFFER_SIZE=${IOF_SLOT} IOF_BAREMETAL_TICK_S=1)
  target_link_libraries(app PRIVATE p256m_verify zcbor)
endif()
