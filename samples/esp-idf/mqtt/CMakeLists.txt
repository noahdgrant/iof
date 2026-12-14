# An ESP-IDF firmware for the ESP32 that checks in with IoF over MQTT and lights an LED
# while a flag is on (README.md). It builds on the ESP-IDF component and its MQTT
# transport, over Wi-Fi on a board and over emulated Ethernet on QEMU.
#
#   idf.py -C samples/esp-idf/mqtt -D IOF_OPERATOR_KEY="$PWD/operator-key.bin" build
cmake_minimum_required(VERSION 3.16)
# IoF from this repository, in place (iof/esp_idf.h). A copy of this folder elsewhere sets
# the path to its checkout.
list(APPEND EXTRA_COMPONENT_DIRS ${CMAKE_CURRENT_LIST_DIR}/../../../agent/ports/esp-idf/iof)
include($ENV{IDF_PATH}/tools/cmake/project.cmake)
project(iof_sample_esp_idf_mqtt)
