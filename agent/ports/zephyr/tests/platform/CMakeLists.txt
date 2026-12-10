cmake_minimum_required(VERSION 3.20.0)
# IoF is a Zephyr module whose root is the repository's (zephyr/module.yml).
list(APPEND ZEPHYR_EXTRA_MODULES ${CMAKE_CURRENT_SOURCE_DIR}/../../../../..)
find_package(Zephyr REQUIRED HINTS $ENV{ZEPHYR_BASE})
project(iof_zephyr_platform_test)

# The firmware names its flag list to the agent (see iof/flags.h).
zephyr_compile_definitions("IOF_FLAGS_HEADER=\"app_flags.h\"")
zephyr_include_directories(src)

target_sources(app PRIVATE src/main.c src/agent.c src/fake_hwinfo.c)
