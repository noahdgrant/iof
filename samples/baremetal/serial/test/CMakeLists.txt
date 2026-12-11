# The sample's signature check on this computer, a project of its own that
# scripts/check.sh builds and tests: agent/ builds from a copy of it and protocol/ alone,
# so nothing there refers to the sample.
#
#   cmake -S samples/baremetal/serial/test -B build
cmake_minimum_required(VERSION 3.16)
project(iof_sample_baremetal_serial_test C)

set(CMAKE_C_STANDARD 99)
set(CMAKE_C_STANDARD_REQUIRED ON)
set(CMAKE_C_EXTENSIONS OFF)
add_compile_options(-Wall -Wextra -Werror)

enable_testing()

include(${CMAKE_CURRENT_LIST_DIR}/../mbedtls.cmake)
add_executable(sample_verify_test verify_test.c)
# check.h is the agent's test support's.
target_include_directories(sample_verify_test PRIVATE
  ${CMAKE_CURRENT_LIST_DIR}/../../../../agent/test-support)
target_link_libraries(sample_verify_test PRIVATE sample_verify)
add_test(NAME sample_baremetal_verify COMMAND sample_verify_test)
