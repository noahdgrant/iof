add_library(iof_linux src/linux_port.c)
target_include_directories(iof_linux PUBLIC include)
target_link_libraries(iof_linux PUBLIC iof_core)

add_executable(linux_port_test test/linux_port_test.c)
target_link_libraries(linux_port_test PRIVATE iof_linux)
add_test(NAME linux_port COMMAND linux_port_test)
