cmake_minimum_required(VERSION 3.16)
project(iof_agent C)

set(CMAKE_C_STANDARD 99)
set(CMAKE_C_STANDARD_REQUIRED ON)
set(CMAKE_C_EXTENSIONS OFF)
add_compile_options(-Wall -Wextra -Werror)

enable_testing()

# The fuzz build (scripts/fuzz.sh): clang, with every target built under AddressSanitizer
# and UBSan, and any sanitizer finding stopping the run.
option(IOF_FUZZ "Build the libFuzzer targets in fuzz/ (clang only)" OFF)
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

# Every test executable links this: check.h, the test firmware's flag list and
# its contact and storage settings.
add_library(iof_test_support INTERFACE)
target_include_directories(iof_test_support INTERFACE core/test core/test/firmware)
target_compile_definitions(iof_test_support INTERFACE
  ${IOF_TEST_FLAGS_HEADER} ${IOF_TEST_CONTACT} ${IOF_TEST_STORAGE})

# The core decodes messages with zcbor (design: agent v1). The Zephyr package takes
# Zephyr's own copy; this build fetches the release pinned here.
include(FetchContent)
FetchContent_Declare(zcbor
  URL https://github.com/NordicSemiconductor/zcbor/archive/refs/tags/0.9.3.tar.gz
  URL_HASH SHA256=6f08cff0418bb6edaab299ad589b829d832646d72d1d87610a0b94dfe4db45e1
  DOWNLOAD_EXTRACT_TIMESTAMP TRUE)
# zcbor has no CMakeLists.txt of its own, so this only downloads it.
FetchContent_MakeAvailable(zcbor)
add_library(zcbor ${zcbor_SOURCE_DIR}/src/zcbor_common.c ${zcbor_SOURCE_DIR}/src/zcbor_decode.c)
target_include_directories(zcbor PUBLIC ${zcbor_SOURCE_DIR}/include)
# zcbor 0.9.3 sets a variable it never reads; that is zcbor's warning, not the agent's.
target_compile_options(zcbor PRIVATE -Wno-unused-but-set-variable)

add_subdirectory(core)
target_link_libraries(iof_core PUBLIC iof_test_support)
add_subdirectory(ports/linux)
if(IOF_FUZZ)
  add_subdirectory(fuzz)
endif()
