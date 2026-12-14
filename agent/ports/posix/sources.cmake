# The files of the MQTT transport for Linux and NuttX (design/posix.md, Transports), the
# only list of them: itself and the rules every port shares (design/transports.md).
# CMakeLists.txt here, agent/ports/nuttx/sources.cmake and docs/linux.md read it.
set(IOF_POSIX_MQTT_SOURCES
  ${CMAKE_CURRENT_LIST_DIR}/src/mqtt.c
  ${CMAKE_CURRENT_LIST_DIR}/../../core/src/mqtt_link.c)
# The serial transport (design/transports.md), with the framing it speaks. A firmware
# builds these only when it uses the transport, and sets the sizes iof/posix_serial.h
# names, which have no default.
set(IOF_POSIX_SERIAL_SOURCES
  ${CMAKE_CURRENT_LIST_DIR}/src/serial.c
  ${CMAKE_CURRENT_LIST_DIR}/../../core/src/serial_frame.c)
