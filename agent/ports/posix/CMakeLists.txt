# The POSIX platform layer for Linux and NuttX (design/posix.md). It guards state
# with a POSIX mutex and checks signatures with OpenSSL's libcrypto, or with mbedTLS
# (-DIOF_POSIX_CRYPTO=mbedtls), the library NuttX carries. NuttX's own build
# (nuttx/Makefile) takes the same sources and defines IOF_POSIX_MBEDTLS.
set(IOF_POSIX_CRYPTO openssl CACHE STRING "The crypto library that checks signatures: openssl or mbedtls")
set_property(CACHE IOF_POSIX_CRYPTO PROPERTY STRINGS openssl mbedtls)
include(${CMAKE_CURRENT_LIST_DIR}/sources.cmake)
add_library(iof_posix src/posix_port.c ${IOF_POSIX_MQTT_SOURCES})
target_include_directories(iof_posix PUBLIC include)
find_package(Threads REQUIRED)
if(IOF_POSIX_CRYPTO STREQUAL "mbedtls")
  include(${CMAKE_CURRENT_LIST_DIR}/../../download.cmake)
  iof_fetch_declare(mbedtls
    URL https://github.com/Mbed-TLS/mbedtls/releases/download/mbedtls-3.6.8/mbedtls-3.6.8.tar.bz2
    URL_HASH SHA256=bc54b818e87f49c0b3281dd85d24adaede0e63b4e822e3fbd49c005a38b9595b
    DOWNLOAD_EXTRACT_TIMESTAMP TRUE)
  # mbedTLS builds with its own warning settings, not this build's -Werror.
  set(ENABLE_PROGRAMS OFF CACHE BOOL "" FORCE)
  set(ENABLE_TESTING OFF CACHE BOOL "" FORCE)
  get_property(strict DIRECTORY PROPERTY COMPILE_OPTIONS)
  set_property(DIRECTORY PROPERTY COMPILE_OPTIONS "")
  FetchContent_MakeAvailable(mbedtls)
  set_property(DIRECTORY PROPERTY COMPILE_OPTIONS "${strict}")
  target_compile_definitions(iof_posix PRIVATE IOF_POSIX_MBEDTLS)
  target_link_libraries(iof_posix PUBLIC iof_core PRIVATE mbedcrypto Threads::Threads)
else()
  find_package(OpenSSL 3 REQUIRED COMPONENTS Crypto)
  target_link_libraries(iof_posix PUBLIC iof_core PRIVATE OpenSSL::Crypto Threads::Threads)
endif()

add_executable(posix_port_test test/posix_port_test.c)
target_link_libraries(posix_port_test PRIVATE iof_posix iof_test_support)
add_test(NAME posix_port COMMAND posix_port_test)

# The agent on this port: a crash that is the death of a process, with a flag on trial.
add_executable(posix_agent_test test/posix_agent_test.c)
target_include_directories(posix_agent_test PRIVATE ${CMAKE_SOURCE_DIR}/core/src)
target_compile_options(posix_agent_test PRIVATE -Wno-unused-function)
target_link_libraries(posix_agent_test PRIVATE iof_core iof_posix iof_test_support)
add_test(NAME posix_agent COMMAND posix_agent_test)

# The signature check, on the crypto library the port is built with.
add_executable(posix_verify_test test/verify_test.c)
target_link_libraries(posix_verify_test PRIVATE iof_posix iof_test_support)
add_test(NAME posix_verify COMMAND posix_verify_test)

# The agent on a system with no fork and no boot ID, as on NuttX: a boot marker file and
# memory the firmware keeps. scripts/test-nuttx.sh builds the same test for NuttX's simulator.
add_executable(posix_restart_test test/restart_test.c)
target_include_directories(posix_restart_test PRIVATE ${CMAKE_SOURCE_DIR}/core/src)
target_compile_options(posix_restart_test PRIVATE -Wno-unused-function)
target_link_libraries(posix_restart_test PRIVATE iof_core iof_posix iof_test_support)
add_test(NAME posix_restart COMMAND posix_restart_test)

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

# The NuttX reset cause, against a stub of NuttX's boardctl header: the port builds it
# from NuttX's own header on NuttX, where scripts/test-nuttx.sh uses it.
add_executable(posix_nuttx_cause_test test/nuttx_cause_test.c src/nuttx.c)
target_include_directories(posix_nuttx_cause_test PRIVATE ${CMAKE_CURRENT_SOURCE_DIR}/test/nuttx_stub)
target_link_libraries(posix_nuttx_cause_test PRIVATE iof_posix iof_test_support)
add_test(NAME posix_nuttx_cause COMMAND posix_nuttx_cause_test)
