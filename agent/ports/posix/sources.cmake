# The files of the MQTT transport for Linux and NuttX (design/posix.md, Transports), the
# only list of them: itself and the rules every port shares (design/transports.md).
# CMakeLists.txt here, agent/ports/nuttx/sources.cmake and docs/linux.md read it.
set(IOF_POSIX_MQTT_SOURCES
  ${CMAKE_CURRENT_LIST_DIR}/src/mqtt.c
  ${CMAKE_CURRENT_LIST_DIR}/../../core/src/mqtt_link.c)
