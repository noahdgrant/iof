# The agent core's own tests (agent/core/test), built against the iof component and run on
# the ESP32, one test per build: -D IOF_CORE_TEST=<name> builds <name>_test.c.
cmake_minimum_required(VERSION 3.16)
list(APPEND EXTRA_COMPONENT_DIRS ${CMAKE_CURRENT_LIST_DIR}/../iof)
include($ENV{IDF_PATH}/tools/cmake/project.cmake)
project(iof_esp_idf_core_test)
