# The project scripts/footprint.sh esp-idf measures (IOF-288): with the environment
# variable IOF_FOOTPRINT_AGENT empty or unset the app prints a line, and with it set it
# also starts the agent on the ESP-IDF layer. IOF_FOOTPRINT_TIME has it time one signature
# check too (IOF-289).
cmake_minimum_required(VERSION 3.16)
if(NOT "$ENV{IOF_FOOTPRINT_AGENT}" STREQUAL "")
  # IoF from this repository, in place, as a firmware takes it (iof/esp_idf.h).
  list(APPEND EXTRA_COMPONENT_DIRS ${CMAKE_CURRENT_LIST_DIR}/../../../agent/ports/esp-idf/iof)
endif()
include($ENV{IDF_PATH}/tools/cmake/project.cmake)
project(iof_footprint)
