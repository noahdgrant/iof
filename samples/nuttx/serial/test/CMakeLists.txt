# The sample's serial link, which uses only POSIX, tested on Linux with a socket pair for
# the serial device. A project of its own, so the agent's build needs nothing from
# samples/; scripts/check.sh core runs it:
#
#   cmake -S samples/nuttx/serial/test -B build
#   cmake --build build
#   (cd build && ctest -R '^sample_nuttx_')
cmake_minimum_required(VERSION 3.16)
project(iof_sample_nuttx_test C)

set(CMAKE_C_STANDARD 99)
set(CMAKE_C_STANDARD_REQUIRED ON)
set(CMAKE_C_EXTENSIONS OFF)
add_compile_options(-Wall -Wextra -Werror)

enable_testing()

# The libraries the test links. The agent's own tests are not built, so ctest is asked for
# this one by name.
add_subdirectory(../../../../agent agent EXCLUDE_FROM_ALL)

add_executable(sample_link_test link_test.c ../src/serial_link.c)
target_include_directories(sample_link_test PRIVATE ../src ../../../../agent/core/src)
# The report size is the test's own; cose_wrap and the rest of the core's test support
# are not all used.
target_compile_definitions(sample_link_test PRIVATE IOF_SERIAL_REPORT_SIZE=256
  _POSIX_C_SOURCE=200809L)
target_compile_options(sample_link_test PRIVATE -Wno-unused-function)
target_link_libraries(sample_link_test PRIVATE iof_serial_frame iof_linux iof_test_support)
add_test(NAME sample_nuttx_link COMMAND sample_link_test)
set_tests_properties(sample_nuttx_link PROPERTIES TIMEOUT 60)
