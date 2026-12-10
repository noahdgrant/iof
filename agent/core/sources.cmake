# The core's source files, the only list of them. agent/core/CMakeLists.txt (Linux)
# and agent/ports/zephyr/CMakeLists.txt (Zephyr) both build the core from it.
set(IOF_CORE_SOURCES
  ${CMAKE_CURRENT_LIST_DIR}/src/platform.c
  ${CMAKE_CURRENT_LIST_DIR}/src/iof.c
  ${CMAKE_CURRENT_LIST_DIR}/src/flag_set.c
  ${CMAKE_CURRENT_LIST_DIR}/src/store.c
)
