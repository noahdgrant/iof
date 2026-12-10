# ST's HAL, ST's device files and Arm's CMSIS core for the STM32L476, each pinned once:
# this FreeRTOS example and the ThreadX one (agent/ports/threadx/examples/stm32l476)
# include it. None has a CMakeLists.txt these builds use, so SOURCE_SUBDIR (a folder that
# does not exist) makes each only a download. Sets stm32_sources, stm32_includes and
# stm32_startup.
include(${CMAKE_CURRENT_LIST_DIR}/../../../../download.cmake)
iof_fetch_declare(stm32_hal
  URL https://github.com/STMicroelectronics/stm32l4xx_hal_driver/archive/refs/tags/v1.13.5.tar.gz
  URL_HASH SHA256=219d749bf866c4d0d5e2c3a125f231c751a283130354bd8f8c6a8e18ca1673ab
  SOURCE_SUBDIR none DOWNLOAD_EXTRACT_TIMESTAMP TRUE)
iof_fetch_declare(stm32_device
  URL https://github.com/STMicroelectronics/cmsis_device_l4/archive/refs/tags/v1.7.4.tar.gz
  URL_HASH SHA256=08e6d46b21cee2b47132c31bc9473c407d136009bf5951031aae141f04da3a05
  SOURCE_SUBDIR none DOWNLOAD_EXTRACT_TIMESTAMP TRUE)
iof_fetch_declare(cmsis_core
  URL https://github.com/ARM-software/CMSIS_6/archive/refs/tags/v6.1.0.tar.gz
  URL_HASH SHA256=d8a044e4b50b7112476d6855a12c729ae2b70b3f77a2a038c23890e9a3515973
  SOURCE_SUBDIR none DOWNLOAD_EXTRACT_TIMESTAMP TRUE)
FetchContent_MakeAvailable(stm32_hal stm32_device cmsis_core)
set(hal ${stm32_hal_SOURCE_DIR})
set(device ${stm32_device_SOURCE_DIR})

set(stm32_sources
  ${hal}/Src/stm32l4xx_hal.c ${hal}/Src/stm32l4xx_hal_cortex.c ${hal}/Src/stm32l4xx_hal_dma.c
  ${hal}/Src/stm32l4xx_hal_exti.c ${hal}/Src/stm32l4xx_hal_flash.c
  ${hal}/Src/stm32l4xx_hal_flash_ex.c ${hal}/Src/stm32l4xx_hal_gpio.c
  ${hal}/Src/stm32l4xx_hal_iwdg.c ${hal}/Src/stm32l4xx_hal_pwr.c
  ${hal}/Src/stm32l4xx_hal_pwr_ex.c ${hal}/Src/stm32l4xx_hal_rcc.c
  ${hal}/Src/stm32l4xx_hal_rcc_ex.c ${hal}/Src/stm32l4xx_hal_uart.c
  ${hal}/Src/stm32l4xx_hal_uart_ex.c
  ${device}/Source/Templates/system_stm32l4xx.c)
set(stm32_includes ${hal}/Inc ${device}/Include ${cmsis_core_SOURCE_DIR}/CMSIS/Core/Include)
set(stm32_startup ${device}/Source/Templates/gcc/startup_stm32l476xx.s)
