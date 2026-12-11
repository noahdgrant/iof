cmake_minimum_required(VERSION 3.16)
project(iof_agent C)

set(CMAKE_C_STANDARD 99)
set(CMAKE_C_STANDARD_REQUIRED ON)
set(CMAKE_C_EXTENSIONS OFF)
add_compile_options(-Wall -Wextra -Werror)

enable_testing()

# The fuzz build (scripts/fuzz.sh): clang, with every target built under AddressSanitizer
# and UBSan, and any sanitizer finding stopping the run.
option(IOF_FUZZ "Build the libFuzzer targets in tests/fuzz (clang only)" OFF)
if(IOF_FUZZ)
  add_compile_options(-fsanitize=fuzzer-no-link,address,undefined -fno-sanitize-recover=all)
  add_link_options(-fsanitize=address,undefined)
endif()

# The firmware that builds the core names its flags and sets its contact limit and
# storage sizes; IoF supplies none of them. These are the Linux test build's, set once
# here and used by iof_test_support and by the build tests in core/CMakeLists.txt.
set(IOF_TEST_FLAGS_HEADER "IOF_FLAGS_HEADER=\"test_flags.h\"")
set(IOF_TEST_CONTACT IOF_CONTACT_LIMIT_S=60 IOF_CONTACT_SAVE_S=59)
set(IOF_TEST_STORAGE IOF_SET_SLOT_SIZE=256 IOF_SET_PIECE_SIZE=64 IOF_RECEIVE_BUFFER_SIZE=512)

# Every test executable links this: what the tests of the core, the ports and the samples
# share, in test-support (check.h, the flag set helpers and the test firmware's flag list),
# and the test firmware's contact and storage settings. A component's other test code is
# its own.
add_library(iof_test_support INTERFACE)
target_include_directories(iof_test_support INTERFACE test-support)
target_compile_definitions(iof_test_support INTERFACE
  ${IOF_TEST_FLAGS_HEADER} ${IOF_TEST_CONTACT} ${IOF_TEST_STORAGE})

include(zcbor.cmake)

add_subdirectory(core)
target_link_libraries(iof_core PUBLIC iof_test_support)
# Every other directory the build adds. One a build has no use for returns at the top of its
# own CMakeLists.txt.
# sorted:start
add_subdirectory(ports/baremetal)
add_subdirectory(ports/chip)
add_subdirectory(ports/esp-idf/test)
add_subdirectory(ports/freertos)
add_subdirectory(ports/linux)
add_subdirectory(ports/posix)
add_subdirectory(ports/threadx)
# sorted:end
# The libFuzzer targets are a test of the core, so they live outside agent/; only the
# fuzz build adds them. Their binaries land in fuzz/ under the build directory.
if(IOF_FUZZ)
  add_subdirectory(../tests/fuzz fuzz)
endif()
