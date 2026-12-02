cmake_minimum_required(VERSION 3.16)
project(iof_agent C)

set(CMAKE_C_STANDARD 99)
set(CMAKE_C_STANDARD_REQUIRED ON)
set(CMAKE_C_EXTENSIONS OFF)
add_compile_options(-Wall -Wextra -Werror)

enable_testing()
add_subdirectory(core)
add_subdirectory(ports/linux)
