# The sample's own part that needs no board: its signature check. A project of its own, so
# the agent's build needs nothing from samples/; scripts/check.sh core runs it:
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
