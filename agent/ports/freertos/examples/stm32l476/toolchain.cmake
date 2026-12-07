# Cross-compiles for the Cortex-M4F of the STM32L476. The compiler's prefix is
# IOF_ARM_PREFIX (default arm-none-eabi-); the Zephyr SDK's is arm-zephyr-eabi-.
if(NOT IOF_ARM_PREFIX)
  set(IOF_ARM_PREFIX arm-none-eabi-)
endif()
set(CMAKE_SYSTEM_NAME Generic)
set(CMAKE_SYSTEM_PROCESSOR arm)
set(CMAKE_C_COMPILER ${IOF_ARM_PREFIX}gcc)
set(CMAKE_ASM_COMPILER ${IOF_ARM_PREFIX}gcc)
set(CMAKE_TRY_COMPILE_TARGET_TYPE STATIC_LIBRARY)
set(CMAKE_C_FLAGS_INIT "-mcpu=cortex-m4 -mthumb -mfloat-abi=hard -mfpu=fpv4-sp-d16")
set(CMAKE_ASM_FLAGS_INIT "-mcpu=cortex-m4 -mthumb -mfloat-abi=hard -mfpu=fpv4-sp-d16")
