add_library(iof_linux src/linux_port.c)
target_include_directories(iof_linux PUBLIC include)
# The port checks signatures with OpenSSL's libcrypto, the library a Linux machine has.
find_package(OpenSSL 3 REQUIRED COMPONENTS Crypto)
target_link_libraries(iof_linux PUBLIC iof_core PRIVATE OpenSSL::Crypto)

add_executable(linux_port_test test/linux_port_test.c)
target_link_libraries(linux_port_test PRIVATE iof_linux iof_test_support)
add_test(NAME linux_port COMMAND linux_port_test)
