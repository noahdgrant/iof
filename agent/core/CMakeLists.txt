add_library(iof_core src/platform.c)
target_include_directories(iof_core PUBLIC include)

add_executable(core_platform_test test/platform_test.c)
target_link_libraries(core_platform_test PRIVATE iof_core)
add_test(NAME core_platform COMMAND core_platform_test)
