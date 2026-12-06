# The POSIX platform layer for Linux and NuttX (design: posix v1). It checks signatures
# with OpenSSL's libcrypto and guards state with a POSIX mutex.
add_library(iof_posix src/posix_port.c src/mqtt.c)
target_include_directories(iof_posix PUBLIC include)
find_package(OpenSSL 3 REQUIRED COMPONENTS Crypto)
find_package(Threads REQUIRED)
target_link_libraries(iof_posix PUBLIC iof_core PRIVATE OpenSSL::Crypto Threads::Threads)

add_executable(posix_port_test test/posix_port_test.c)
target_link_libraries(posix_port_test PRIVATE iof_posix iof_test_support)
add_test(NAME posix_port COMMAND posix_port_test)

# The agent on this port: a crash that is the death of a process, with a flag on trial.
add_executable(posix_agent_test test/posix_agent_test.c)
target_include_directories(posix_agent_test PRIVATE ${CMAKE_SOURCE_DIR}/core/src)
target_compile_options(posix_agent_test PRIVATE -Wno-unused-function)
target_link_libraries(posix_agent_test PRIVATE iof_core iof_posix iof_test_support)
add_test(NAME posix_agent COMMAND posix_agent_test)

# The MQTT transport, with a fake MQTT client and the real core.
add_executable(posix_mqtt_test test/mqtt_test.c)
target_include_directories(posix_mqtt_test PRIVATE ${CMAKE_SOURCE_DIR}/core/src)
target_compile_options(posix_mqtt_test PRIVATE -Wno-unused-function)
target_link_libraries(posix_mqtt_test PRIVATE iof_core iof_posix iof_test_support)
add_test(NAME posix_mqtt COMMAND posix_mqtt_test)

# The program scripts/test-board-linux.sh runs on a real Linux board. Not a ctest test.
add_executable(posix_board_test board/board_test.c)
target_include_directories(posix_board_test PRIVATE ${CMAKE_SOURCE_DIR}/core/src)
target_compile_options(posix_board_test PRIVATE -Wno-unused-function)
target_link_libraries(posix_board_test PRIVATE iof_core iof_posix iof_test_support)
