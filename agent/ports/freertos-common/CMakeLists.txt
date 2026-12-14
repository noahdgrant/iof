# The agent's task on the FreeRTOS kernel's API (design/platforms.md), which FreeRTOS
# (../freertos) and ESP-IDF (../esp-idf) build, and the kernel itself on Linux, on
# FreeRTOS's POSIX port, which runs its tasks as threads, for the tests of both. The kernel
# is pinned in kernel.cmake, and is downloaded as zcbor is.
# What is tested here needs no platform: the build settings. The transports run in the tests
# of the ports that build them.
include(${CMAKE_CURRENT_LIST_DIR}/kernel.cmake)
FetchContent_MakeAvailable(freertos_kernel)
set(kernel ${freertos_kernel_SOURCE_DIR})
set(posix ${kernel}/portable/ThirdParty/GCC/Posix)

# The kernel is not the agent's code, and its sources don't build clean under -Werror.
add_library(freertos_posix STATIC
  ${kernel}/tasks.c ${kernel}/queue.c ${kernel}/list.c ${kernel}/stream_buffer.c
  ${kernel}/portable/MemMang/heap_3.c ${posix}/port.c ${posix}/utils/wait_for_event.c)
target_include_directories(freertos_posix PUBLIC
  ${kernel}/include ${posix} linux)
target_compile_options(freertos_posix PRIVATE -w)
# The port uses POSIX calls that -std=c99 hides.
target_compile_definitions(freertos_posix PUBLIC _GNU_SOURCE)
find_package(Threads REQUIRED)
target_link_libraries(freertos_posix PUBLIC Threads::Threads)

add_library(iof_freertos_task src/freertos_task.c)
target_include_directories(iof_freertos_task PUBLIC include)
target_compile_definitions(iof_freertos_task PUBLIC
  IOF_FREERTOS_TASK_STACK_WORDS=8192 IOF_FREERTOS_TICK_S=1 IOF_FREERTOS_REPORT_SIZE=256)
target_link_libraries(iof_freertos_task PUBLIC freertos_posix iof_core)

# The task's build settings have no default: each missing one stops the build.
set(iof_freertos_syntax ${CMAKE_C_COMPILER} -std=c99 -fsyntax-only -Wall -Wextra -Werror
  -I${CMAKE_CURRENT_SOURCE_DIR}/include
  -I${CMAKE_CURRENT_SOURCE_DIR}/../../core/include
  -I${CMAKE_CURRENT_SOURCE_DIR}/../../test-support -I${kernel}/include -I${posix}
  -I${CMAKE_CURRENT_SOURCE_DIR}/linux -D${IOF_TEST_FLAGS_HEADER})
set(iof_freertos_all -DIOF_FREERTOS_TASK_STACK_WORDS=8192 -DIOF_FREERTOS_TICK_S=1
  -DIOF_FREERTOS_REPORT_SIZE=256 -DIOF_RECEIVE_BUFFER_SIZE=512)
set(iof_freertos_task ${CMAKE_CURRENT_SOURCE_DIR}/src/freertos_task.c)
add_test(NAME build_freertos_settings COMMAND ${iof_freertos_syntax} ${iof_freertos_all}
  ${iof_freertos_task})
foreach(setting IOF_FREERTOS_TASK_STACK_WORDS IOF_FREERTOS_TICK_S IOF_FREERTOS_REPORT_SIZE
    IOF_RECEIVE_BUFFER_SIZE)
  set(settings ${iof_freertos_all})
  list(FILTER settings EXCLUDE REGEX "^-D${setting}=")
  string(TOLOWER ${setting} name)
  add_test(NAME build_freertos_without_${name} COMMAND ${iof_freertos_syntax} ${settings}
    ${iof_freertos_task})
  set_tests_properties(build_freertos_without_${name} PROPERTIES
    PASS_REGULAR_EXPRESSION "#error \"Define ${setting},")
endforeach()

# The serial link's own settings (src/freertos_serial.c) have no default either.
set(iof_serial_settings IOF_SERIAL_TASK_STACK_WORDS=8192 IOF_SERIAL_RX_QUEUE_BYTES=2048)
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
