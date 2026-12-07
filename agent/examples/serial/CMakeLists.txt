# The serial example's framing, portable C, and its test (connectors/serial-example/README.md).
add_library(iof_serial_frame src/serial_frame.c)
target_include_directories(iof_serial_frame PUBLIC include)

add_executable(serial_frame_test test/frame_test.c)
target_link_libraries(serial_frame_test PRIVATE iof_serial_frame iof_test_support)
add_test(NAME serial_frame COMMAND serial_frame_test)

# The transport for a firmware with no operating system, with the bare metal layer. The
# fuzz build has no bare metal layer (agent/ports/baremetal/CMakeLists.txt).
if(NOT IOF_FUZZ)
  add_executable(serial_baremetal_test test/baremetal_test.c baremetal/serial.c)
  target_include_directories(serial_baremetal_test PRIVATE baremetal ../../core/src)
  target_compile_definitions(serial_baremetal_test PRIVATE IOF_SERIAL_REPORT_SIZE=256)
  target_compile_options(serial_baremetal_test PRIVATE -Wno-unused-function)
  target_link_libraries(serial_baremetal_test PRIVATE iof_serial_frame iof_baremetal iof_linux
    iof_test_support)
  add_test(NAME serial_baremetal COMMAND serial_baremetal_test)
endif()
