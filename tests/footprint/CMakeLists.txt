cmake_minimum_required(VERSION 3.20.0)
# IoF is a Zephyr module whose root is the repository's (zephyr/module.yml).
list(APPEND ZEPHYR_EXTRA_MODULES ${CMAKE_CURRENT_SOURCE_DIR}/../..)
find_package(Zephyr REQUIRED HINTS $ENV{ZEPHYR_BASE})
project(iof_footprint)

zephyr_compile_definitions("IOF_FLAGS_HEADER=\"app_flags.h\"")
zephyr_include_directories(src)
# scripts/footprint.sh's second build, which times a signature check (IOF-289).
if(IOF_TIME)
  zephyr_compile_definitions(IOF_TIME)
  zephyr_include_directories(common)
endif()

target_sources(app PRIVATE src/main.c)
