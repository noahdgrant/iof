# The IoF agent's sources for a NuttX build, in the one place a firmware's own
# CMakeLists.txt and this directory's both read (design/posix.md). The firmware names
# its flags header (IOF_FLAGS_HEADER) and sets its contact limit and storage sizes, and
# adds the compile definition IOF_POSIX_MBEDTLS so that mbedTLS checks signatures.
#
# Sets IOF_NUTTX_SOURCES, IOF_NUTTX_INCLUDES and IOF_NUTTX_ZCBOR_SOURCES, and
# IOF_NUTTX_SERIAL_SOURCES, the serial transport (iof/posix_serial.h), which a firmware
# that uses it adds to its sources, with the settings that header names. The zcbor is
# the release the other builds use, fetched by agent/zcbor.cmake, which also defines a
# library named zcbor that NuttX does not build.
# This directory is linked into a NuttX apps tree, so resolve the link before going up.
get_filename_component(here ${CMAKE_CURRENT_LIST_DIR} REALPATH)
get_filename_component(IOF_AGENT_DIR ${here}/../.. REALPATH)
include(${IOF_AGENT_DIR}/core/sources.cmake)
include(${IOF_AGENT_DIR}/zcbor.cmake)
include(${IOF_AGENT_DIR}/ports/posix/sources.cmake)
set_target_properties(zcbor PROPERTIES EXCLUDE_FROM_ALL TRUE)
set(IOF_NUTTX_ZCBOR_SOURCES ${zcbor_SOURCE_DIR}/src/zcbor_common.c
                            ${zcbor_SOURCE_DIR}/src/zcbor_decode.c)
set(IOF_NUTTX_SOURCES ${IOF_CORE_SOURCES} ${IOF_NUTTX_ZCBOR_SOURCES}
  ${IOF_AGENT_DIR}/ports/posix/src/posix_port.c
  ${IOF_POSIX_MQTT_SOURCES})
set(IOF_NUTTX_SERIAL_SOURCES ${IOF_POSIX_SERIAL_SOURCES})
# The reset cause needs a board that answers boardctl's BOARDIOC_RESET_CAUSE, which the
# simulator does not.
if(CONFIG_BOARDCTL_RESET_CAUSE)
  list(APPEND IOF_NUTTX_SOURCES ${IOF_AGENT_DIR}/ports/nuttx/src/nuttx.c)
endif()
set(IOF_NUTTX_INCLUDES ${IOF_AGENT_DIR}/core/include ${IOF_AGENT_DIR}/core/src
  ${IOF_AGENT_DIR}/ports/nuttx/include ${IOF_AGENT_DIR}/ports/posix/include
  ${zcbor_SOURCE_DIR}/include)
