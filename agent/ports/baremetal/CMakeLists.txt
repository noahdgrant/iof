# The bare metal layer (design/platforms.md), tested on Linux with no operating
# system: a main loop is all it needs.
iof_builds_on(chip)

add_library(iof_baremetal src/baremetal.c)
target_include_directories(iof_baremetal PUBLIC include PRIVATE ../chip/src)
target_compile_definitions(iof_baremetal PUBLIC IOF_BAREMETAL_TICK_S=10)
target_link_libraries(iof_baremetal PUBLIC iof_chip iof_core)

add_executable(baremetal_test test/baremetal_test.c)
target_include_directories(baremetal_test PRIVATE ../../core/src)
target_compile_options(baremetal_test PRIVATE -Wno-unused-function)
target_link_libraries(baremetal_test PRIVATE iof_baremetal iof_test_platform iof_test_support)
add_test(NAME baremetal COMMAND baremetal_test)
# A fatal error call that never reached the watchdog would hang.
set_tests_properties(baremetal PROPERTIES TIMEOUT 120)

# The MQTT transport (src/baremetal_mqtt.c), with a fake client. The wrap counts its server
# contacts. It reaches into the core's src only for flag_set_support.h.
add_executable(baremetal_mqtt_test test/mqtt_test.c src/baremetal_mqtt.c)
target_include_directories(baremetal_mqtt_test PRIVATE ../../core/src)
target_compile_options(baremetal_mqtt_test PRIVATE -Wno-unused-function)
target_link_libraries(baremetal_mqtt_test PRIVATE iof_baremetal iof_mqtt_link iof_test_platform
  iof_test_support -Wl,--wrap=iof_core_contact)
add_test(NAME baremetal_mqtt COMMAND baremetal_mqtt_test)

# The serial example's main loop transport (src/baremetal_serial.c), with the test as the
# other end of the link.
add_executable(serial_baremetal_test test/serial_test.c src/baremetal_serial.c)
target_include_directories(serial_baremetal_test PRIVATE ../../core/src)
target_compile_definitions(serial_baremetal_test PRIVATE IOF_SERIAL_REPORT_SIZE=256)
target_compile_options(serial_baremetal_test PRIVATE -Wno-unused-function)
target_link_libraries(serial_baremetal_test PRIVATE iof_serial_frame iof_baremetal iof_test_platform
  iof_test_support)
add_test(NAME serial_baremetal COMMAND serial_baremetal_test)

# The layer's build settings have no default: each missing one stops the build.
set(iof_baremetal_syntax ${CMAKE_C_COMPILER} -std=c99 -fsyntax-only -Wall -Wextra -Werror
  -I${CMAKE_CURRENT_SOURCE_DIR}/include -I${CMAKE_CURRENT_SOURCE_DIR}/../chip/include
  -I${CMAKE_CURRENT_SOURCE_DIR}/../chip/src
  -I${CMAKE_CURRENT_SOURCE_DIR}/../../core/include
  -I${CMAKE_CURRENT_SOURCE_DIR}/../../test-support -D${IOF_TEST_FLAGS_HEADER})
set(iof_baremetal_all -DIOF_BAREMETAL_TICK_S=10 -DIOF_RECEIVE_BUFFER_SIZE=512)
set(iof_baremetal_source ${CMAKE_CURRENT_SOURCE_DIR}/src/baremetal.c)
add_test(NAME build_baremetal_settings COMMAND ${iof_baremetal_syntax} ${iof_baremetal_all}
  ${iof_baremetal_source})
foreach(setting IOF_BAREMETAL_TICK_S IOF_RECEIVE_BUFFER_SIZE)
  set(settings ${iof_baremetal_all})
  list(FILTER settings EXCLUDE REGEX "^-D${setting}=")
  string(TOLOWER ${setting} name)
  add_test(NAME build_baremetal_without_${name} COMMAND ${iof_baremetal_syntax} ${settings}
    ${iof_baremetal_source})
  set_tests_properties(build_baremetal_without_${name} PROPERTIES
    PASS_REGULAR_EXPRESSION "#error \"Define ${setting},")
endforeach()
