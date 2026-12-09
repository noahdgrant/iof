# The agent in a Linux program, taking flag sets from IoF over the serial link (IOF-146,
# IOF-151). The README says how to run it.
#
#   cmake -S samples/linux/serial -B build
#   cmake --build build
#
# Needs OpenSSL 3. zcbor is downloaded, pinned.
cmake_minimum_required(VERSION 3.16)
project(iof_linux_serial C)

set(CMAKE_C_STANDARD 99)
set(CMAKE_C_STANDARD_REQUIRED ON)
set(CMAKE_C_EXTENSIONS OFF)
set(iof_root ${CMAKE_CURRENT_LIST_DIR}/../../..)

include(${iof_root}/agent/zcbor.cmake)
include(${iof_root}/agent/core/sources.cmake)
include(${iof_root}/agent/core/iof_flags.cmake)
find_package(OpenSSL 3 REQUIRED COMPONENTS Crypto)
find_package(Threads REQUIRED)

# The program names its flags and sets the agent's sizes and its limit on time without
# server contact; IoF supplies none of them.
set(iof_settings
  IOF_CONTACT_LIMIT_S=3600 IOF_CONTACT_SAVE_S=600
  IOF_SET_SLOT_SIZE=1024 IOF_SET_PIECE_SIZE=256 IOF_RECEIVE_BUFFER_SIZE=1024
  IOF_SERIAL_REPORT_SIZE=512)

add_executable(iof-linux-sample
  src/main.c
  src/serial_link.c
  ${IOF_CORE_SOURCES}
  ${iof_root}/agent/ports/posix/src/posix_port.c
  ${iof_root}/agent/examples/serial/src/serial_frame.c)
target_include_directories(iof-linux-sample PRIVATE
  src
  ${iof_root}/agent/core/include
  ${iof_root}/agent/ports/posix/include
  ${iof_root}/agent/examples/serial/include)
target_compile_definitions(iof-linux-sample PRIVATE ${iof_settings})
# The flags are the files of flags/.
iof_declare_flags(iof-linux-sample ${CMAKE_CURRENT_LIST_DIR}/flags)
target_compile_options(iof-linux-sample PRIVATE -Wall -Wextra -Werror)
target_link_libraries(iof-linux-sample PRIVATE zcbor OpenSSL::Crypto Threads::Threads)
