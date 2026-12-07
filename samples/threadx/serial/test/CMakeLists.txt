# The sample's own parts that need no board: its signature check, and its serial link on
# ThreadX's Linux port. A project of its own, so the agent's build needs nothing from
# samples/; scripts/check.sh core runs it:
#
#   cmake -S samples/threadx/serial/test -B build
#   cmake --build build
#   (cd build && ctest -R '^sample_threadx_')
cmake_minimum_required(VERSION 3.16)
project(iof_sample_threadx_test C)

set(CMAKE_C_STANDARD 99)
set(CMAKE_C_STANDARD_REQUIRED ON)
set(CMAKE_C_EXTENSIONS OFF)
add_compile_options(-Wall -Wextra -Werror)

enable_testing()

# The libraries the tests link. The agent's own tests are not built, so ctest is asked for
# these by name.
add_subdirectory(../../../../agent agent EXCLUDE_FROM_ALL)
include(${CMAKE_CURRENT_LIST_DIR}/../mbedtls.cmake)

add_executable(sample_verify_test verify_test.c)
target_link_libraries(sample_verify_test PRIVATE iof_sample_verify iof_test_support iof_core)
target_link_options(sample_verify_test PRIVATE -Wl,--gc-sections)
add_test(NAME sample_threadx_verify COMMAND sample_verify_test)

add_executable(sample_link_test link_test.c ../src/serial_link.c)
target_include_directories(sample_link_test PRIVATE ../src ../../../../agent/core/src)
# cose_wrap and the rest of the core's test support, not all of which this test uses.
target_compile_options(sample_link_test PRIVATE -Wno-unused-function)
target_link_libraries(sample_link_test PRIVATE iof_threadx iof_serial_frame iof_linux
  iof_test_support)
add_test(NAME sample_threadx_link COMMAND sample_link_test)
set_tests_properties(sample_threadx_link PROPERTIES TIMEOUT 120)
