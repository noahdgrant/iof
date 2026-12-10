# The zcbor the core decodes messages with (design/agent.md), for every build of the core
# outside Zephyr: agent/CMakeLists.txt includes this file, so every such build uses the one
# release pinned here. The Zephyr package takes Zephyr's own copy.
# Defines the library zcbor.
include(${CMAKE_CURRENT_LIST_DIR}/download.cmake)
iof_fetch_declare(zcbor
  URL https://github.com/NordicSemiconductor/zcbor/archive/refs/tags/0.9.3.tar.gz
  URL_HASH SHA256=6f08cff0418bb6edaab299ad589b829d832646d72d1d87610a0b94dfe4db45e1
  DOWNLOAD_EXTRACT_TIMESTAMP TRUE)
# zcbor has no CMakeLists.txt of its own, so this only downloads it.
FetchContent_MakeAvailable(zcbor)
add_library(zcbor ${zcbor_SOURCE_DIR}/src/zcbor_common.c ${zcbor_SOURCE_DIR}/src/zcbor_decode.c)
target_include_directories(zcbor PUBLIC ${zcbor_SOURCE_DIR}/include)
# zcbor 0.9.3 sets a variable it never reads; that is zcbor's warning, not the agent's.
target_compile_options(zcbor PRIVATE -Wno-unused-but-set-variable)
