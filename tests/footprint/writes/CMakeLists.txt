# Counts the agent's writes to its store over a day (IOF-290), on the test platform:
# the core is the one every platform builds, so what it writes is the same on each.
# scripts/footprint.sh writes builds and runs it.
cmake_minimum_required(VERSION 3.16)
project(iof_footprint_writes C)
set(CMAKE_C_STANDARD 99)
set(CMAKE_C_EXTENSIONS ON)
set(iof_root ${CMAKE_CURRENT_LIST_DIR}/../../..)
include(${iof_root}/agent/zcbor.cmake)
include(${iof_root}/agent/core/sources.cmake)
find_package(OpenSSL 3 REQUIRED COMPONENTS Crypto)
find_package(Threads REQUIRED)
add_executable(writes main.c ${IOF_CORE_SOURCES} ${iof_root}/agent/test-support/platform/src/test_platform.c
  ${iof_root}/agent/ports/posix/src/posix_port.c)
target_include_directories(writes PRIVATE ${iof_root}/agent/core/include
  ${iof_root}/agent/test-support/platform/include ${iof_root}/agent/ports/posix/include ../src)
# The values of the schedule the release notes state (scripts/footprint.sh).
target_compile_definitions(writes PRIVATE "IOF_FLAGS_HEADER=\"app_flags.h\""
  IOF_CONTACT_LIMIT_S=86400 IOF_CONTACT_SAVE_S=600
  IOF_SET_SLOT_SIZE=1024 IOF_SET_PIECE_SIZE=256 IOF_RECEIVE_BUFFER_SIZE=1024)
target_compile_options(writes PRIVATE -Wall -Wextra -Werror)
target_link_libraries(writes PRIVATE zcbor OpenSSL::Crypto Threads::Threads)
