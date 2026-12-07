# The serial example's framing, portable C, and its test (connectors/serial-example/README.md).
add_library(iof_serial_frame src/serial_frame.c)
target_include_directories(iof_serial_frame PUBLIC include)

add_executable(serial_frame_test test/frame_test.c)
target_link_libraries(serial_frame_test PRIVATE iof_serial_frame iof_test_support)
add_test(NAME serial_frame COMMAND serial_frame_test)
