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

# The folders of ports/ with tests that run on Linux: each platform's, and the layers several
# platforms build on (chip, freertos-common and posix), which belong to none.
set(IOF_EVERY_PORT
# sorted:start
  baremetal
  chip
  chip/examples
  esp-idf/test
  freertos
  freertos-common
  nuttx/test
  posix
  threadx
# sorted:end
)
set(IOF_PORTS "" CACHE STRING
  "The folders of ports/ to build, as a list, each with what it builds on; every one when empty")
set(ports ${IOF_PORTS})
# The fuzz build links only the core's parsers.
if(NOT ports AND NOT IOF_FUZZ)
  set(ports ${IOF_EVERY_PORT})
endif()

# iof_builds_on(<folder of ports/>...): the CMakeLists.txt that calls it links what those
# folders define. They are added below, each once, however many ask for them.
function(iof_builds_on)
  set_property(GLOBAL APPEND PROPERTY iof_ports ${ARGN})
endfunction()

add_subdirectory(core)
target_link_libraries(iof_core PUBLIC iof_test_support)
# The core's tests run on the test platform, as most ports' do, so every build has it.
add_subdirectory(test-support/platform)
iof_builds_on(${ports})
set(added)
while(TRUE)
  get_property(wanted GLOBAL PROPERTY iof_ports)
  list(REMOVE_ITEM wanted ${added} "")
  if(NOT wanted)
    break()
  endif()
  list(GET wanted 0 port)
  add_subdirectory(ports/${port})
  list(APPEND added ${port})
endwhile()

# The libFuzzer targets are a test of the core, so they live outside agent/; only the
# fuzz build adds them. Their binaries land in fuzz/ under the build directory.
if(IOF_FUZZ)
  add_subdirectory(../tests/fuzz fuzz)
endif()
