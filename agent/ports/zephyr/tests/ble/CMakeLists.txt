cmake_minimum_required(VERSION 3.20.0)
# IoF is a Zephyr module whose root is the repository's (zephyr/module.yml).
list(APPEND ZEPHYR_EXTRA_MODULES ${CMAKE_CURRENT_SOURCE_DIR}/../../../../..)
find_package(Zephyr REQUIRED HINTS $ENV{ZEPHYR_BASE})
project(iof_zephyr_ble_test)

# The firmware names its flag list to the agent (see iof/flags.h).
zephyr_compile_definitions("IOF_FLAGS_HEADER=\"app_flags.h\"")
zephyr_include_directories(src)

# The shared vectors the tests send, as C initialisers: a hex file's bytes, less its
# comment lines.
set(vectors ${CMAKE_CURRENT_SOURCE_DIR}/../../../../../protocol/vectors)
set(generated ${CMAKE_CURRENT_BINARY_DIR}/vectors)
foreach(vector signed-flag-set/ok-large keys/key-1-public)
  set(hex ${vectors}/${vector}.hex)
  set_property(DIRECTORY APPEND PROPERTY CMAKE_CONFIGURE_DEPENDS ${hex})
  file(STRINGS ${hex} lines)
  set(bytes "")
  foreach(line IN LISTS lines)
    if(NOT line MATCHES "^#")
      string(REGEX REPLACE "([0-9a-fA-F][0-9a-fA-F])" "0x\\1," line "${line}")
      string(APPEND bytes "${line}\n")
    endif()
  endforeach()
  get_filename_component(name ${vector} NAME)
  file(WRITE ${generated}/${name}.inc "${bytes}")
endforeach()
target_include_directories(app PRIVATE ${generated})

# The link's rules are private to the package, so the test reaches them by their header.
target_include_directories(app PRIVATE ${CMAKE_CURRENT_SOURCE_DIR}/../../src)
target_sources(app PRIVATE src/main.c)
