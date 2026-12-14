# The FreeRTOS layer and transport (design/platforms.md), tested on FreeRTOS's POSIX
# port, which runs the kernel's tasks as threads on Linux. The kernel is pinned in
# kernel.cmake, and is downloaded as zcbor is.
# The fuzz build links only the core's parsers, and an operating system's threads gain
# nothing from a sanitizer.
if(IOF_FUZZ)
  return()
endif()

include(${CMAKE_CURRENT_LIST_DIR}/kernel.cmake)
FetchContent_MakeAvailable(freertos_kernel)
set(kernel ${freertos_kernel_SOURCE_DIR})
set(posix ${kernel}/portable/ThirdParty/GCC/Posix)

# The kernel is not the agent's code, and its sources don't build clean under -Werror.
add_library(freertos_posix STATIC
  ${kernel}/tasks.c ${kernel}/queue.c ${kernel}/list.c ${kernel}/stream_buffer.c
  ${kernel}/portable/MemMang/heap_3.c ${posix}/port.c ${posix}/utils/wait_for_event.c)
target_include_directories(freertos_posix PUBLIC
  ${kernel}/include ${posix} test)
target_compile_options(freertos_posix PRIVATE -w)
# The port uses POSIX calls that -std=c99 hides.
target_compile_definitions(freertos_posix PUBLIC _GNU_SOURCE)
find_package(Threads REQUIRED)
target_link_libraries(freertos_posix PUBLIC Threads::Threads)

add_library(iof_freertos src/freertos_port.c src/freertos_transport.c)
target_include_directories(iof_freertos PUBLIC include PRIVATE ../chip/src)
target_compile_definitions(iof_freertos PUBLIC
  IOF_FREERTOS_TASK_STACK_WORDS=8192 IOF_FREERTOS_TICK_S=1 IOF_FREERTOS_REPORT_SIZE=256)
target_link_libraries(iof_freertos PUBLIC iof_chip freertos_posix iof_core)

add_executable(freertos_test test/freertos_test.c)
target_include_directories(freertos_test PRIVATE ../chip/src ../../core/src)
target_compile_options(freertos_test PRIVATE -Wno-unused-function)
target_link_libraries(freertos_test PRIVATE iof_freertos iof_linux iof_test_support)
add_test(NAME freertos COMMAND freertos_test)
# A test that stops waiting for the watchdog would hang.
set_tests_properties(freertos PROPERTIES TIMEOUT 120)

# The MQTT transport (src/freertos_mqtt.c), with a fake client. The wrap counts its server
# contacts.
add_executable(freertos_mqtt_test test/mqtt_test.c src/freertos_mqtt.c)
target_compile_options(freertos_mqtt_test PRIVATE -Wno-unused-function)
target_include_directories(freertos_mqtt_test PRIVATE ../../core/src)
target_link_libraries(freertos_mqtt_test PRIVATE iof_freertos iof_mqtt_link iof_linux
  iof_test_support -Wl,--wrap=iof_core_contact)
add_test(NAME freertos_mqtt COMMAND freertos_mqtt_test)
add_test(NAME freertos_mqtt_transport_taken COMMAND freertos_mqtt_test taken)
set_tests_properties(freertos_mqtt freertos_mqtt_transport_taken PROPERTIES TIMEOUT 120)

# The transport's build settings have no default: each missing one stops the build.
set(iof_freertos_syntax ${CMAKE_C_COMPILER} -std=c99 -fsyntax-only -Wall -Wextra -Werror
  -I${CMAKE_CURRENT_SOURCE_DIR}/include -I${CMAKE_CURRENT_SOURCE_DIR}/../chip/include
  -I${CMAKE_CURRENT_SOURCE_DIR}/../../core/include
  -I${CMAKE_CURRENT_SOURCE_DIR}/../../test-support -I${kernel}/include -I${posix}
  -I${CMAKE_CURRENT_SOURCE_DIR}/test -D${IOF_TEST_FLAGS_HEADER})
set(iof_freertos_all -DIOF_FREERTOS_TASK_STACK_WORDS=8192 -DIOF_FREERTOS_TICK_S=1
  -DIOF_FREERTOS_REPORT_SIZE=256 -DIOF_RECEIVE_BUFFER_SIZE=512)
# A build with the MQTT transport compiles both, and it has the settings of the port's.
set(iof_freertos_transport ${CMAKE_CURRENT_SOURCE_DIR}/src/freertos_transport.c
  ${CMAKE_CURRENT_SOURCE_DIR}/src/freertos_mqtt.c)
add_test(NAME build_freertos_settings COMMAND ${iof_freertos_syntax} ${iof_freertos_all}
  ${iof_freertos_transport})
foreach(setting IOF_FREERTOS_TASK_STACK_WORDS IOF_FREERTOS_TICK_S IOF_FREERTOS_REPORT_SIZE
    IOF_RECEIVE_BUFFER_SIZE)
  set(settings ${iof_freertos_all})
  list(FILTER settings EXCLUDE REGEX "^-D${setting}=")
  string(TOLOWER ${setting} name)
  add_test(NAME build_freertos_without_${name} COMMAND ${iof_freertos_syntax} ${settings}
    ${iof_freertos_transport})
  set_tests_properties(build_freertos_without_${name} PROPERTIES
    PASS_REGULAR_EXPRESSION "#error \"Define ${setting},")
endforeach()

# The STM32L476 example's record store, on a RAM flash: no board needed to test its
# recovery after a failed write or a cut in power.
add_executable(store_test examples/stm32l476/test/store_test.c
  examples/stm32l476/src/store_log.c)
target_include_directories(store_test PRIVATE examples/stm32l476/src)
target_link_libraries(store_test PRIVATE iof_core iof_test_support)
add_test(NAME stm32l476_store COMMAND store_test)

# The serial example's FreeRTOS transport (src/freertos_serial.c), with the test as the
# other end of the link. The wrap counts its server contacts.
set(iof_serial_settings IOF_SERIAL_TASK_STACK_WORDS=8192 IOF_SERIAL_RX_QUEUE_BYTES=2048)
add_executable(freertos_link_test test/serial_test.c src/freertos_serial.c)
target_include_directories(freertos_link_test PRIVATE ../../core/src)
target_compile_definitions(freertos_link_test PRIVATE ${iof_serial_settings})
target_compile_options(freertos_link_test PRIVATE -Wno-unused-function)
target_link_libraries(freertos_link_test PRIVATE iof_freertos iof_serial_frame iof_linux
  iof_test_support -Wl,--wrap=iof_core_contact)
add_test(NAME freertos_serial_link COMMAND freertos_link_test)
set_tests_properties(freertos_serial_link PROPERTIES TIMEOUT 120)

# The link's own settings have no default either.
foreach(setting IOF_SERIAL_TASK_STACK_WORDS IOF_SERIAL_RX_QUEUE_BYTES)
  set(settings ${iof_serial_settings})
  list(FILTER settings EXCLUDE REGEX "^${setting}=")
  list(TRANSFORM settings PREPEND -D)
  string(TOLOWER ${setting} name)
  add_test(NAME build_freertos_without_${name} COMMAND ${iof_freertos_syntax}
    ${iof_freertos_all} ${settings} ${CMAKE_CURRENT_SOURCE_DIR}/src/freertos_serial.c)
  set_tests_properties(build_freertos_without_${name} PROPERTIES
    PASS_REGULAR_EXPRESSION "#error \"Define ${setting},")
endforeach()
