# The test platform: the core's platform in memory on Linux, with a power cut and a crash a
# test can ask for. The core's tests and most ports' run on it, and no firmware does: an
# agent on Linux is ports/posix.
# It checks signatures with the POSIX port's check, which uses OpenSSL.
iof_builds_on(posix)
add_library(iof_test_platform src/test_platform.c)
target_include_directories(iof_test_platform PUBLIC include)
target_link_libraries(iof_test_platform PUBLIC iof_core PRIVATE iof_posix)

add_executable(test_platform_test test/test_platform_test.c)
target_link_libraries(test_platform_test PRIVATE iof_test_platform iof_test_support)
add_test(NAME test_platform COMMAND test_platform_test)
