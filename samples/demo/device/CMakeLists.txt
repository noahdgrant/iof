# The demo's simulated device (samples/demo): the Linux sample's program, samples/linux/serial,
# with more flags and a behaviour of its own, src/behaviour.c, in place of the greeting. The
# demo stage of the Dockerfile builds it.
#
#   cmake -S samples/demo/device -B build
#   cmake --build build
#
# It makes two programs, as a fleet runs more than one firmware: iof-demo-device declares the
# flags of flags/, and iof-demo-device-2.1.0, firmware 2.1.0's, those of flags-2.1.0/ too.
#
# Needs OpenSSL 3. zcbor is downloaded, pinned.
cmake_minimum_required(VERSION 3.16)
project(iof_demo_device C)

set(CMAKE_C_STANDARD 99)
set(CMAKE_C_STANDARD_REQUIRED ON)
set(CMAKE_C_EXTENSIONS OFF)
set(iof_root ${CMAKE_CURRENT_LIST_DIR}/../../..)
set(sample ${iof_root}/samples/linux/serial/src)

include(${iof_root}/agent/zcbor.cmake)
include(${iof_root}/agent/core/sources.cmake)
include(${iof_root}/agent/core/iof_flags.cmake)
include(${iof_root}/agent/ports/posix/sources.cmake)
find_package(OpenSSL 3 REQUIRED COMPONENTS Crypto)
find_package(Threads REQUIRED)

# demo_device(<program> <folder of flags>)
function(demo_device program flags)
  add_executable(${program}
    ${sample}/main.c
    src/behaviour.c
    ${IOF_CORE_SOURCES}
    ${iof_root}/agent/ports/posix/src/posix_port.c
    ${IOF_POSIX_SERIAL_SOURCES})
  target_include_directories(${program} PRIVATE
    ${sample}
    ${iof_root}/agent/core/include
    ${iof_root}/agent/ports/posix/include)
  target_compile_definitions(${program} PRIVATE
    IOF_CONTACT_LIMIT_S=3600 IOF_CONTACT_SAVE_S=600
    IOF_SET_SLOT_SIZE=1024 IOF_SET_PIECE_SIZE=256 IOF_RECEIVE_BUFFER_SIZE=1024
    IOF_SERIAL_REPORT_SIZE=512)
  iof_declare_flags(${program} ${flags})
  target_compile_options(${program} PRIVATE -Wall -Wextra -Werror)
  target_link_libraries(${program} PRIVATE zcbor OpenSSL::Crypto Threads::Threads)
endfunction()

demo_device(iof-demo-device ${CMAKE_CURRENT_LIST_DIR}/flags)

# Firmware 2.1.0's flags, both folders' files in one.
set(flags_2_1_0 ${CMAKE_CURRENT_BINARY_DIR}/flags-2.1.0)
file(REMOVE_RECURSE ${flags_2_1_0})
file(COPY ${CMAKE_CURRENT_LIST_DIR}/flags/ ${CMAKE_CURRENT_LIST_DIR}/flags-2.1.0/
  DESTINATION ${flags_2_1_0})
demo_device(iof-demo-device-2.1.0 ${flags_2_1_0})
