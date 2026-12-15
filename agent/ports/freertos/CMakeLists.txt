# The FreeRTOS layer (design/platforms.md), tested on FreeRTOS's POSIX port with the
# task of ../freertos-common, which also builds the kernel.
iof_builds_on(chip freertos-common)
add_library(iof_freertos src/freertos_port.c)
target_include_directories(iof_freertos PUBLIC include PRIVATE ../chip/src)
target_link_libraries(iof_freertos PUBLIC iof_chip iof_freertos_task freertos_posix iof_core)

add_executable(freertos_test test/freertos_test.c)
target_include_directories(freertos_test PRIVATE ../chip/src ../../core/src)
target_compile_options(freertos_test PRIVATE -Wno-unused-function)
target_link_libraries(freertos_test PRIVATE iof_freertos iof_test_platform iof_test_support)
add_test(NAME freertos COMMAND freertos_test)
# A test that stops waiting for the watchdog would hang.
set_tests_properties(freertos PROPERTIES TIMEOUT 120)

# The MQTT transport (src/freertos_mqtt.c), with a fake client. The wrap counts its server
# contacts.
add_executable(freertos_mqtt_test test/mqtt_test.c src/freertos_mqtt.c)
target_compile_options(freertos_mqtt_test PRIVATE -Wno-unused-function)
target_include_directories(freertos_mqtt_test PRIVATE ../../core/src)
target_link_libraries(freertos_mqtt_test PRIVATE iof_freertos iof_mqtt_link iof_test_platform
  iof_test_support -Wl,--wrap=iof_core_contact)
add_test(NAME freertos_mqtt COMMAND freertos_mqtt_test)
add_test(NAME freertos_mqtt_task_taken COMMAND freertos_mqtt_test taken)
set_tests_properties(freertos_mqtt freertos_mqtt_task_taken PROPERTIES TIMEOUT 120)

# The MQTT transport needs the build settings of the FreeRTOS task and no others.
include(${CMAKE_CURRENT_LIST_DIR}/../freertos-common/kernel.cmake)
FetchContent_MakeAvailable(freertos_kernel)
set(kernel ${freertos_kernel_SOURCE_DIR})
set(iof_freertos_mqtt_syntax ${CMAKE_C_COMPILER} -std=c99 -fsyntax-only -Wall -Wextra -Werror
  -I${CMAKE_CURRENT_SOURCE_DIR}/include -I${CMAKE_CURRENT_SOURCE_DIR}/../freertos-common/include
  -I${CMAKE_CURRENT_SOURCE_DIR}/../../core/include
  -I${CMAKE_CURRENT_SOURCE_DIR}/../../test-support
  -I${kernel}/include -I${kernel}/portable/ThirdParty/GCC/Posix
  -I${CMAKE_CURRENT_SOURCE_DIR}/../freertos-common/linux
  -D${IOF_TEST_FLAGS_HEADER} -DIOF_FREERTOS_TASK_STACK_WORDS=8192 -DIOF_FREERTOS_TICK_S=1
  -DIOF_FREERTOS_REPORT_SIZE=256 -DIOF_RECEIVE_BUFFER_SIZE=512)
add_test(NAME build_freertos_mqtt_settings COMMAND ${iof_freertos_mqtt_syntax}
  ${CMAKE_CURRENT_SOURCE_DIR}/src/freertos_mqtt.c)

# The serial example's transport on FreeRTOS (../freertos-common/src/freertos_serial.c), with
# the test as the other end of the link. The wrap counts its server contacts.
set(iof_serial_settings IOF_SERIAL_TASK_STACK_WORDS=8192 IOF_SERIAL_RX_QUEUE_BYTES=2048)
add_executable(freertos_link_test test/serial_test.c
  ../freertos-common/src/freertos_serial.c)
target_include_directories(freertos_link_test PRIVATE ../../core/src)
target_compile_definitions(freertos_link_test PRIVATE ${iof_serial_settings})
target_compile_options(freertos_link_test PRIVATE -Wno-unused-function)
target_link_libraries(freertos_link_test PRIVATE iof_freertos iof_serial_frame iof_test_platform
  iof_test_support -Wl,--wrap=iof_core_contact)
add_test(NAME freertos_serial_link COMMAND freertos_link_test)
set_tests_properties(freertos_serial_link PROPERTIES TIMEOUT 120)
