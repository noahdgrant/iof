# A ThreadX firmware that checks in with IoF over MQTT, with coreMQTT, and prints a line
# while a flag is on (README.md). It runs on ThreadX's Linux port, as a program on Linux.
#
#   cmake -S samples/threadx/mqtt -B build-threadx-mqtt \
#     -DIOF_OPERATOR_KEY="$PWD/operator-key.bin"
#
# Needs OpenSSL 3. The kernel, coreMQTT and zcbor are downloaded, each pinned.
cmake_minimum_required(VERSION 3.16)
project(iof_sample_threadx_mqtt C)

set(CMAKE_C_STANDARD 99)
set(CMAKE_C_STANDARD_REQUIRED ON)
set(CMAKE_C_EXTENSIONS OFF)
set(iof_root ${CMAKE_CURRENT_LIST_DIR}/../../..)
set(agent ${iof_root}/agent)
set(examples ${agent}/ports/chip/examples)

# The operator's public key, the 65 bytes of an uncompressed P-256 point, becomes a C
# initialiser. It has no default: a key anyone knows lets anyone sign flag sets.
if(NOT IOF_OPERATOR_KEY OR NOT EXISTS "${IOF_OPERATOR_KEY}")
  message(FATAL_ERROR "Set IOF_OPERATOR_KEY to the absolute path of the operator's public "
    "key, 65 bytes (samples/threadx/mqtt/README.md)")
endif()
set_property(DIRECTORY APPEND PROPERTY CMAKE_CONFIGURE_DEPENDS ${IOF_OPERATOR_KEY})
file(READ ${IOF_OPERATOR_KEY} hex HEX)
string(LENGTH "${hex}" digits)
if(NOT digits EQUAL 130 OR NOT hex MATCHES "^04")
  message(FATAL_ERROR "${IOF_OPERATOR_KEY} is not an uncompressed P-256 point: 65 bytes, "
    "the first 0x04 (samples/threadx/mqtt/README.md)")
endif()
string(REGEX REPLACE "([0-9a-f][0-9a-f])" "0x\\1," bytes "${hex}")
file(WRITE ${CMAKE_CURRENT_BINARY_DIR}/generated/operator_key.inc "${bytes}\n")

include(${agent}/ports/threadx/kernel.cmake)
include(${examples}/coremqtt/coremqtt.cmake)
include(${agent}/zcbor.cmake)
include(${agent}/core/sources.cmake)
include(${agent}/core/iof_flags.cmake)
FetchContent_MakeAvailable(threadx)
set(kernel ${threadx_SOURCE_DIR})
set(linux ${kernel}/ports/linux/gnu)
find_package(OpenSSL 3 REQUIRED COMPONENTS Crypto)
find_package(Threads REQUIRED)

# The firmware names its flags and sets the agent's sizes and times; IoF supplies none of
# them. The connector's --max-packet-bytes covers IOF_THREADX_REPORT_SIZE.
set(iof_settings
  IOF_CONTACT_LIMIT_S=3600 IOF_CONTACT_SAVE_S=600
  IOF_SET_SLOT_SIZE=1024 IOF_SET_PIECE_SIZE=256 IOF_RECEIVE_BUFFER_SIZE=1024
  IOF_THREADX_THREAD_STACK_BYTES=16384 IOF_THREADX_TICK_S=1 IOF_THREADX_REPORT_SIZE=512)

# Code that is not IoF's builds without -Werror and its warnings.
file(GLOB kernel_sources ${kernel}/common/src/*.c ${linux}/src/*.c)
add_library(vendor STATIC ${kernel_sources} ${iof_coremqtt_sources})
target_include_directories(vendor PUBLIC
  ${kernel}/common/inc ${linux}/inc ${iof_coremqtt_includes})
# The kernel's port and this program use POSIX calls that -std=c99 hides; defined empty, as
# the POSIX port's file defines it for itself. coreMQTT runs with its own settings.
target_compile_definitions(vendor PUBLIC _GNU_SOURCE= MQTT_DO_NOT_USE_CUSTOM_CONFIG)
target_compile_options(vendor PRIVATE -w)
target_link_libraries(vendor PUBLIC Threads::Threads)

add_executable(iof-threadx-mqtt-sample
  src/main.c ${examples}/posix/src/chip_posix.c
  ${IOF_CORE_SOURCES}
  ${agent}/core/src/mqtt_link.c
  ${agent}/ports/chip/src/chip.c
  ${agent}/ports/threadx/src/threadx_port.c
  ${agent}/ports/threadx/src/threadx_transport.c
  ${agent}/ports/threadx/src/threadx_mqtt.c
  ${agent}/ports/posix/src/posix_port.c)
target_include_directories(iof-threadx-mqtt-sample PRIVATE
  ${examples}/posix/src ${CMAKE_CURRENT_BINARY_DIR}/generated
  ${agent}/core/include ${agent}/ports/chip/include ${agent}/ports/chip/src
  ${agent}/ports/threadx/include ${agent}/ports/posix/include)
target_compile_definitions(iof-threadx-mqtt-sample PRIVATE ${iof_settings})
# The flags are the files of flags/.
iof_declare_flags(iof-threadx-mqtt-sample ${CMAKE_CURRENT_LIST_DIR}/flags)
target_compile_options(iof-threadx-mqtt-sample PRIVATE -Wall -Wextra -Werror)
target_link_libraries(iof-threadx-mqtt-sample PRIVATE vendor zcbor OpenSSL::Crypto)
