# The sample's serial link, with a fake clock and the core's test platform. A project of
# its own, so the agent's build needs nothing from samples/; scripts/test-linux-sample.sh
# runs it:
#
#   cmake -S samples/linux/serial/test -B build
#   cmake --build build
#   (cd build && ctest -R '^sample_linux_')
cmake_minimum_required(VERSION 3.16)
project(iof_sample_linux_test C)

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
target_compile_definitions(sample_link_test PRIVATE IOF_SERIAL_REPORT_SIZE=256)
# cose_wrap and the rest of the core's test support, not all of which this test uses.
target_compile_options(sample_link_test PRIVATE -Wno-unused-function)
target_link_libraries(sample_link_test PRIVATE iof_serial_frame iof_linux iof_test_support)
add_test(NAME sample_linux_link COMMAND sample_link_test)
