# The ThreadX layer and transport (design/platforms.md), tested on ThreadX's Linux
# port, which runs the kernel's threads as threads on Linux. ThreadX is pinned in
# kernel.cmake, and is downloaded as zcbor is.
iof_builds_on(chip)

include(${CMAKE_CURRENT_LIST_DIR}/kernel.cmake)
FetchContent_MakeAvailable(threadx)
set(kernel ${threadx_SOURCE_DIR})
set(linux ${kernel}/ports/linux/gnu)

# The kernel is not the agent's code, and its sources don't build clean under -Werror.
file(GLOB kernel_sources ${kernel}/common/src/*.c ${linux}/src/*.c)
add_library(threadx_linux STATIC ${kernel_sources})
target_include_directories(threadx_linux PUBLIC ${kernel}/common/inc ${linux}/inc)
target_compile_options(threadx_linux PRIVATE -w)
# The port uses POSIX calls that -std=c99 hides.
target_compile_definitions(threadx_linux PUBLIC _GNU_SOURCE)
find_package(Threads REQUIRED)
target_link_libraries(threadx_linux PUBLIC Threads::Threads)

add_library(iof_threadx src/threadx_port.c src/threadx_transport.c)
target_include_directories(iof_threadx PUBLIC include PRIVATE ../chip/src)
target_compile_definitions(iof_threadx PUBLIC
  IOF_THREADX_THREAD_STACK_BYTES=16384 IOF_THREADX_TICK_S=1 IOF_THREADX_REPORT_SIZE=256)
target_link_libraries(iof_threadx PUBLIC iof_chip threadx_linux iof_core)

add_executable(threadx_test test/threadx_test.c)
target_include_directories(threadx_test PRIVATE ../../core/src)
target_compile_options(threadx_test PRIVATE -Wno-unused-function)
target_link_libraries(threadx_test PRIVATE iof_threadx iof_test_platform iof_test_support)
add_test(NAME threadx COMMAND threadx_test)
# A test that stops waiting for the watchdog would hang.
set_tests_properties(threadx PROPERTIES TIMEOUT 120)

# The transport's build settings have no default: each missing one stops the build.
set(iof_threadx_syntax ${CMAKE_C_COMPILER} -std=c99 -D_GNU_SOURCE -fsyntax-only -Wall -Wextra
  -Werror -I${CMAKE_CURRENT_SOURCE_DIR}/include -I${CMAKE_CURRENT_SOURCE_DIR}/../chip/include
  -I${CMAKE_CURRENT_SOURCE_DIR}/../../core/include
  -I${CMAKE_CURRENT_SOURCE_DIR}/../../test-support -isystem ${kernel}/common/inc
  -isystem ${linux}/inc -D${IOF_TEST_FLAGS_HEADER})
set(iof_threadx_all -DIOF_THREADX_THREAD_STACK_BYTES=16384 -DIOF_THREADX_TICK_S=1
  -DIOF_THREADX_REPORT_SIZE=256 -DIOF_RECEIVE_BUFFER_SIZE=512)
set(iof_threadx_transport ${CMAKE_CURRENT_SOURCE_DIR}/src/threadx_transport.c)
add_test(NAME build_threadx_settings COMMAND ${iof_threadx_syntax} ${iof_threadx_all}
  ${iof_threadx_transport})
foreach(setting IOF_THREADX_THREAD_STACK_BYTES IOF_THREADX_TICK_S IOF_THREADX_REPORT_SIZE
    IOF_RECEIVE_BUFFER_SIZE)
  set(settings ${iof_threadx_all})
  list(FILTER settings EXCLUDE REGEX "^-D${setting}=")
  string(TOLOWER ${setting} name)
  add_test(NAME build_threadx_without_${name} COMMAND ${iof_threadx_syntax} ${settings}
    ${iof_threadx_transport})
  set_tests_properties(build_threadx_without_${name} PROPERTIES
    PASS_REGULAR_EXPRESSION "#error \"Define ${setting},")
endforeach()

# The MQTT transport (src/threadx_mqtt.c), with a fake client. The wrap counts its server
# contacts. It reaches into the core's src only for flag_set_support.h.
add_executable(threadx_mqtt_test test/mqtt_test.c src/threadx_mqtt.c)
target_include_directories(threadx_mqtt_test PRIVATE ../../core/src)
target_compile_options(threadx_mqtt_test PRIVATE -Wno-unused-function)
target_link_libraries(threadx_mqtt_test PRIVATE iof_threadx iof_mqtt_link iof_test_platform
  iof_test_support -Wl,--wrap=iof_core_contact)
add_test(NAME threadx_mqtt COMMAND threadx_mqtt_test)
add_test(NAME threadx_mqtt_transport_taken COMMAND threadx_mqtt_test taken)
set_tests_properties(threadx_mqtt threadx_mqtt_transport_taken PROPERTIES TIMEOUT 120)

# The serial example's ThreadX transport (src/threadx_serial.c), with the test as the other
# end of the link. The wrap counts its server contacts.
set(iof_serial_settings IOF_SERIAL_THREAD_STACK_BYTES=16384 IOF_SERIAL_RX_QUEUE_BYTES=2048)
add_executable(threadx_link_test test/serial_test.c src/threadx_serial.c)
target_include_directories(threadx_link_test PRIVATE ../../core/src)
target_compile_definitions(threadx_link_test PRIVATE ${iof_serial_settings})
target_compile_options(threadx_link_test PRIVATE -Wno-unused-function)
target_link_libraries(threadx_link_test PRIVATE iof_threadx iof_serial_frame iof_test_platform
  iof_test_support -Wl,--wrap=iof_core_contact)
add_test(NAME threadx_serial_link COMMAND threadx_link_test)
set_tests_properties(threadx_serial_link PROPERTIES TIMEOUT 120)

# The link's own settings have no default either.
foreach(setting IOF_SERIAL_THREAD_STACK_BYTES IOF_SERIAL_RX_QUEUE_BYTES)
  set(settings ${iof_serial_settings})
  list(FILTER settings EXCLUDE REGEX "^${setting}=")
  list(TRANSFORM settings PREPEND -D)
  string(TOLOWER ${setting} name)
  add_test(NAME build_threadx_without_${name} COMMAND ${iof_threadx_syntax}
    ${iof_threadx_all} ${settings} ${CMAKE_CURRENT_SOURCE_DIR}/src/threadx_serial.c)
  set_tests_properties(build_threadx_without_${name} PROPERTIES
    PASS_REGULAR_EXPRESSION "#error \"Define ${setting},")
endforeach()
