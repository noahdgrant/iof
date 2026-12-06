cmake_minimum_required(VERSION 3.20.0)
# IoF is a Zephyr module whose root is the repository's (zephyr/module.yml).
list(APPEND ZEPHYR_EXTRA_MODULES ${CMAKE_CURRENT_SOURCE_DIR}/../../..)
find_package(Zephyr REQUIRED HINTS $ENV{ZEPHYR_BASE})
project(iof_end_to_end_ble_device)

# The firmware names its flag list to the agent (see iof/flags.h).
zephyr_compile_definitions("IOF_FLAGS_HEADER=\"app_flags.h\"")
zephyr_include_directories(src)

# The public half of protocol/vectors/keys/key-1-private.pem, which the test's IoF
# server signs with, as a C initialiser: the hex file's bytes, less its comment lines.
set(hex ${CMAKE_CURRENT_SOURCE_DIR}/../../../protocol/vectors/keys/key-1-public.hex)
set_property(DIRECTORY APPEND PROPERTY CMAKE_CONFIGURE_DEPENDS ${hex})
file(STRINGS ${hex} lines)
set(bytes "")
foreach(line IN LISTS lines)
  if(NOT line MATCHES "^#")
    string(REGEX REPLACE "([0-9a-fA-F][0-9a-fA-F])" "0x\\1," line "${line}")
    string(APPEND bytes "${line}\n")
  endif()
endforeach()
file(WRITE ${CMAKE_CURRENT_BINARY_DIR}/generated/key-1-public.inc "${bytes}")
target_include_directories(app PRIVATE ${CMAKE_CURRENT_BINARY_DIR}/generated)

# The BLE transport's rules need no Bluetooth stack, so this device builds them in
# beside the agent and stands a simulated gateway board in for the radio.
target_include_directories(app PRIVATE ${CMAKE_CURRENT_SOURCE_DIR}/../../../agent/zephyr/src)
target_sources(app PRIVATE src/main.c ../../../agent/zephyr/src/ble_link.c)
