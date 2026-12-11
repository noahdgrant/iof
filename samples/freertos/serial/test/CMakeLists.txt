# The signature check of the sample, built and tested on Linux. A project of its own: the
# agent/ build takes nothing from samples/, so agent/ and protocol/ are all it needs.
cmake_minimum_required(VERSION 3.16)
project(iof_sample_freertos_serial_test C)

set(CMAKE_C_STANDARD 99)
set(CMAKE_C_STANDARD_REQUIRED ON)
set(CMAKE_C_EXTENSIONS OFF)
enable_testing()

set(sample ${CMAKE_CURRENT_LIST_DIR}/..)
set(core ${sample}/../../../agent/core)
include(${sample}/mbedtls.cmake)

# Mbed TLS is not IoF's code, and its sources don't build clean under -Werror. p256-m's
# signing calls PSA's generator, which the check never reaches, so unused code is dropped.
add_library(p256 STATIC ${iof_p256_sources})
target_include_directories(p256 PUBLIC ${iof_p256_includes})
target_compile_definitions(p256 PUBLIC ${iof_p256_config})
target_compile_options(p256 PRIVATE -w -ffunction-sections -fdata-sections)

add_executable(verify_p256_test verify_p256_test.c ${sample}/src/verify_p256.c)
target_include_directories(verify_p256_test PRIVATE ${sample}/src ${core}/include
  ${sample}/../../../agent/test-support)
target_compile_options(verify_p256_test PRIVATE -Wall -Wextra -Werror)
target_link_libraries(verify_p256_test PRIVATE p256 -Wl,--gc-sections)
add_test(NAME sample_verify_p256 COMMAND verify_p256_test)
