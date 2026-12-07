cmake_minimum_required(VERSION 3.16)
# IoF from this repository, in place, as a firmware takes it (iof/esp_idf.h).
list(APPEND EXTRA_COMPONENT_DIRS ${CMAKE_CURRENT_LIST_DIR}/../iof)
include($ENV{IDF_PATH}/tools/cmake/project.cmake)
project(iof_esp_idf_test)
