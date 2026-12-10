# The program scripts/footprint.sh linux measures (IOF-288): with IOF_AGENT off it prints a
# line, and with it on it also starts the agent on the POSIX layer. The difference is what
# the agent adds. IOF_TIME has it time one signature check too (IOF-289).
cmake_minimum_required(VERSION 3.16)
project(iof_footprint_linux C)
set(CMAKE_C_STANDARD 99)
set(CMAKE_C_EXTENSIONS ON)
set(iof_root ${CMAKE_CURRENT_LIST_DIR}/../../..)
option(IOF_AGENT "Build the program with the agent" OFF)
option(IOF_TIME "Time a signature check" OFF)
set(IOF_SLOT "" CACHE STRING "The agent's slot size, in bytes")
add_executable(app main.c)
target_compile_options(app PRIVATE -Wall -Wextra -Werror -Os -ffunction-sections -fdata-sections)
target_link_libraries(app PRIVATE -Wl,--gc-sections)
if(IOF_AGENT)
  include(${iof_root}/agent/zcbor.cmake)
  include(${iof_root}/agent/core/sources.cmake)
  find_package(OpenSSL 3 REQUIRED COMPONENTS Crypto)
  find_package(Threads REQUIRED)
  target_sources(app PRIVATE ${IOF_CORE_SOURCES} ${iof_root}/agent/ports/posix/src/posix_port.c)
  target_include_directories(app PRIVATE ${iof_root}/agent/core/include
    ${iof_root}/agent/ports/posix/include ../src ../common)
  target_compile_definitions(app PRIVATE IOF_AGENT "IOF_FLAGS_HEADER=\"app_flags.h\""
    IOF_CONTACT_LIMIT_S=3600 IOF_CONTACT_SAVE_S=600 IOF_SET_SLOT_SIZE=${IOF_SLOT}
    IOF_SET_PIECE_SIZE=256 IOF_RECEIVE_BUFFER_SIZE=${IOF_SLOT}
    $<$<BOOL:${IOF_TIME}>:IOF_TIME>)
  target_link_libraries(app PRIVATE zcbor OpenSSL::Crypto Threads::Threads)
endif()
