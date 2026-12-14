# The device of the serial transport's end-to-end test on ThreadX's Linux port (IOF-332):
# the agent on the ThreadX port with its serial transport, built by
# scripts/test-threadx-serial.sh. Its flags and the key it trusts are the ThreadX sample's.
#
#   cmake -S tests/end-to-end/threadx-serial-device -B build-threadx-serial
#
# Needs OpenSSL 3. The kernel and zcbor are downloaded, each pinned.
cmake_minimum_required(VERSION 3.16)
project(iof_threadx_serial_device C)

set(CMAKE_C_STANDARD 99)
set(CMAKE_C_STANDARD_REQUIRED ON)
set(CMAKE_C_EXTENSIONS OFF)
set(iof_root ${CMAKE_CURRENT_LIST_DIR}/../../..)
set(agent ${iof_root}/agent)
set(sample ${iof_root}/samples/threadx/serial)

include(${agent}/ports/threadx/kernel.cmake)
include(${agent}/zcbor.cmake)
include(${agent}/core/sources.cmake)
include(${agent}/core/iof_flags.cmake)
FetchContent_MakeAvailable(threadx)
set(kernel ${threadx_SOURCE_DIR})
set(linux ${kernel}/ports/linux/gnu)
find_package(OpenSSL 3 REQUIRED COMPONENTS Crypto)
find_package(Threads REQUIRED)

set(iof_settings
  IOF_CONTACT_LIMIT_S=3600 IOF_CONTACT_SAVE_S=600
  IOF_SET_SLOT_SIZE=1024 IOF_SET_PIECE_SIZE=256 IOF_RECEIVE_BUFFER_SIZE=1024
  IOF_THREADX_THREAD_STACK_BYTES=16384 IOF_THREADX_TICK_S=1 IOF_THREADX_REPORT_SIZE=512
  IOF_SERIAL_THREAD_STACK_BYTES=16384 IOF_SERIAL_RX_QUEUE_BYTES=1024)

# The kernel is not IoF's and builds without -Werror and its warnings.
file(GLOB kernel_sources ${kernel}/common/src/*.c ${linux}/src/*.c)
add_library(vendor STATIC ${kernel_sources})
target_include_directories(vendor PUBLIC ${kernel}/common/inc ${linux}/inc)
# The kernel's port and this program use POSIX calls that -std=c99 hides; defined empty, as
# the POSIX port's file defines it for itself.
target_compile_definitions(vendor PUBLIC _GNU_SOURCE=)
target_compile_options(vendor PRIVATE -w)
target_link_libraries(vendor PUBLIC Threads::Threads)

add_executable(iof-threadx-serial-device
  main.c
  ${IOF_CORE_SOURCES}
  ${agent}/core/src/serial_frame.c
  ${agent}/ports/chip/src/chip.c
  ${agent}/ports/threadx/src/threadx_port.c
  ${agent}/ports/threadx/src/threadx_transport.c
  ${agent}/ports/threadx/src/threadx_serial.c
  ${agent}/ports/posix/src/posix_port.c)
target_include_directories(iof-threadx-serial-device PRIVATE
  ${sample}/src ${agent}/core/include ${agent}/ports/chip/include ${agent}/ports/chip/src
  ${agent}/ports/threadx/include ${agent}/ports/posix/include)
target_compile_definitions(iof-threadx-serial-device PRIVATE ${iof_settings})
iof_declare_flags(iof-threadx-serial-device ${sample}/flags)
target_compile_options(iof-threadx-serial-device PRIVATE -Wall -Wextra -Werror)
target_link_libraries(iof-threadx-serial-device PRIVATE vendor zcbor OpenSSL::Crypto)
