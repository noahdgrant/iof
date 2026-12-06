# The agent on FreeRTOS on the STM32L476 Discovery kit: the worked example of the chip
# struct (IOF-150; design: platforms v1) and the crash test application built on it
# (scripts/test-board-crashes.sh runs it on the board).
#
#   cmake -GNinja -S agent/ports/freertos/examples/stm32l476 -B build \
#     -DCMAKE_TOOLCHAIN_FILE=toolchain.cmake [-DIOF_ARM_PREFIX=arm-none-eabi-]
#
# The kernel, ST's HAL, ST's device files and Arm's CMSIS core are downloaded, each pinned.
cmake_minimum_required(VERSION 3.16)
project(iof_freertos_stm32l476 C ASM)

set(CMAKE_C_STANDARD 99)
set(CMAKE_C_EXTENSIONS ON)
set(iof_root ${CMAKE_CURRENT_LIST_DIR}/../../../../..)

include(FetchContent)
# The kernel is pinned in kernel.cmake, which the POSIX test build shares. None of the
# others has a CMakeLists.txt this build uses, so SOURCE_SUBDIR (a folder that does not
# exist) makes each only a download.
include(${iof_root}/agent/ports/freertos/kernel.cmake)
FetchContent_Declare(stm32_hal
  URL https://github.com/STMicroelectronics/stm32l4xx_hal_driver/archive/refs/tags/v1.13.5.tar.gz
  URL_HASH SHA256=219d749bf866c4d0d5e2c3a125f231c751a283130354bd8f8c6a8e18ca1673ab
  SOURCE_SUBDIR none DOWNLOAD_EXTRACT_TIMESTAMP TRUE)
FetchContent_Declare(stm32_device
  URL https://github.com/STMicroelectronics/cmsis_device_l4/archive/refs/tags/v1.7.4.tar.gz
  URL_HASH SHA256=08e6d46b21cee2b47132c31bc9473c407d136009bf5951031aae141f04da3a05
  SOURCE_SUBDIR none DOWNLOAD_EXTRACT_TIMESTAMP TRUE)
FetchContent_Declare(cmsis_core
  URL https://github.com/ARM-software/CMSIS_6/archive/refs/tags/v6.1.0.tar.gz
  URL_HASH SHA256=d8a044e4b50b7112476d6855a12c729ae2b70b3f77a2a038c23890e9a3515973
  SOURCE_SUBDIR none DOWNLOAD_EXTRACT_TIMESTAMP TRUE)
FetchContent_MakeAvailable(freertos_kernel stm32_hal stm32_device cmsis_core)
set(kernel ${freertos_kernel_SOURCE_DIR})
set(hal ${stm32_hal_SOURCE_DIR})
set(device ${stm32_device_SOURCE_DIR})

# The firmware names its flags and sets the agent's sizes; IoF supplies none of them. The
# flags are the crash tests' (tests/board-crash/src/app_flags.h).
include(${iof_root}/agent/zcbor.cmake)
include(${iof_root}/agent/core/sources.cmake)
set(iof_settings
  "IOF_FLAGS_HEADER=\"app_flags.h\"" IOF_CONTACT_LIMIT_NEVER
  IOF_SET_SLOT_SIZE=1024 IOF_SET_PIECE_SIZE=256 IOF_RECEIVE_BUFFER_SIZE=1024
  IOF_FREERTOS_TASK_STACK_WORDS=1024 IOF_FREERTOS_TICK_S=1 IOF_FREERTOS_REPORT_SIZE=256)

# Code that is not the agent's or this example's builds without -Werror and its warnings.
add_library(vendor STATIC
  ${kernel}/tasks.c ${kernel}/queue.c ${kernel}/list.c ${kernel}/stream_buffer.c
  ${kernel}/portable/GCC/ARM_CM4F/port.c
  ${hal}/Src/stm32l4xx_hal.c ${hal}/Src/stm32l4xx_hal_cortex.c ${hal}/Src/stm32l4xx_hal_dma.c
  ${hal}/Src/stm32l4xx_hal_exti.c ${hal}/Src/stm32l4xx_hal_flash.c
  ${hal}/Src/stm32l4xx_hal_flash_ex.c ${hal}/Src/stm32l4xx_hal_gpio.c
  ${hal}/Src/stm32l4xx_hal_iwdg.c ${hal}/Src/stm32l4xx_hal_pwr.c
  ${hal}/Src/stm32l4xx_hal_pwr_ex.c ${hal}/Src/stm32l4xx_hal_rcc.c
  ${hal}/Src/stm32l4xx_hal_rcc_ex.c ${hal}/Src/stm32l4xx_hal_uart.c
  ${hal}/Src/stm32l4xx_hal_uart_ex.c
  ${device}/Source/Templates/system_stm32l4xx.c)
target_include_directories(vendor PUBLIC
  src ${kernel}/include ${kernel}/portable/GCC/ARM_CM4F ${hal}/Inc ${device}/Include
  ${cmsis_core_SOURCE_DIR}/CMSIS/Core/Include)
target_compile_definitions(vendor PUBLIC STM32L476xx USE_HAL_DRIVER)
target_compile_options(vendor PRIVATE -w -Os -ffunction-sections -fdata-sections)

add_executable(crash
  ${IOF_CORE_SOURCES}
  ${iof_root}/agent/ports/chip/src/chip.c
  ${iof_root}/agent/ports/freertos/src/freertos_port.c
  ${iof_root}/agent/ports/freertos/src/freertos_transport.c
  src/chip_stm32l476.c src/store_log.c src/crash_main.c
  ${device}/Source/Templates/gcc/startup_stm32l476xx.s)
target_include_directories(crash PRIVATE
  ${iof_root}/agent/core/include ${iof_root}/agent/ports/chip/include
  ${iof_root}/agent/ports/freertos/include ${iof_root}/agent/ports/freertos/src
  ${iof_root}/tests/board-crash/src)
target_compile_definitions(crash PRIVATE ${iof_settings})
target_compile_options(crash PRIVATE -Wall -Wextra -Werror -Os -g -ffunction-sections
  -fdata-sections)
target_link_libraries(crash PRIVATE vendor zcbor
  -T${CMAKE_CURRENT_LIST_DIR}/STM32L476XG.ld -specs=nano.specs -specs=nosys.specs
  -Wl,--gc-sections -Wl,-Map=crash.map)
set_target_properties(crash PROPERTIES SUFFIX .elf)
