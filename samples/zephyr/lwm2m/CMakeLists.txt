cmake_minimum_required(VERSION 3.20.0)
# West finds IoF as a project of west.yml, so the application names no module path.
find_package(Zephyr REQUIRED HINTS $ENV{ZEPHYR_BASE})
project(iof_sample_lwm2m)

zephyr_include_directories(src)

target_sources(app PRIVATE src/main.c)
