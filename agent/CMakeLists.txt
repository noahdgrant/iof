cmake_minimum_required(VERSION 3.16)
project(iof_agent C)

set(CMAKE_C_STANDARD 99)
set(CMAKE_C_STANDARD_REQUIRED ON)
set(CMAKE_C_EXTENSIONS OFF)
add_compile_options(-Wall -Wextra -Werror)

enable_testing()

# The firmware that builds the core names its flags and sets its contact limit;
# IoF supplies neither. These are the Linux test build's, set once here and used
# by iof_test_support and by the build tests in core/CMakeLists.txt.
set(IOF_TEST_FLAGS_HEADER "IOF_FLAGS_HEADER=\"test_flags.h\"")
set(IOF_TEST_CONTACT IOF_CONTACT_LIMIT_S=60 IOF_CONTACT_SAVE_S=59)

# Every test executable links this: check.h, the test firmware's flag list and
# its contact settings.
add_library(iof_test_support INTERFACE)
target_include_directories(iof_test_support INTERFACE core/test core/test/firmware)
target_compile_definitions(iof_test_support INTERFACE
  ${IOF_TEST_FLAGS_HEADER} ${IOF_TEST_CONTACT})

add_subdirectory(core)
target_link_libraries(iof_core PUBLIC iof_test_support)
add_subdirectory(ports/linux)
