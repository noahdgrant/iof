# The zcbor the core decodes messages with (design: agent v1), for every build of the core
# outside Zephyr: agent/CMakeLists.txt and research/spikes/set-size/report include this file, so
# both build with the one release pinned here. The Zephyr package takes Zephyr's own copy.
# Defines the library zcbor.
include(FetchContent)
FetchContent_Declare(zcbor
  URL https://github.com/NordicSemiconductor/zcbor/archive/refs/tags/0.9.3.tar.gz
  URL_HASH SHA256=6f08cff0418bb6edaab299ad589b829d832646d72d1d87610a0b94dfe4db45e1
  DOWNLOAD_EXTRACT_TIMESTAMP TRUE)
# zcbor has no CMakeLists.txt of its own, so this only downloads it.
FetchContent_MakeAvailable(zcbor)
add_library(zcbor ${zcbor_SOURCE_DIR}/src/zcbor_common.c ${zcbor_SOURCE_DIR}/src/zcbor_decode.c)
target_include_directories(zcbor PUBLIC ${zcbor_SOURCE_DIR}/include)
# zcbor 0.9.3 sets a variable it never reads; that is zcbor's warning, not the agent's.
target_compile_options(zcbor PRIVATE -Wno-unused-but-set-variable)
