# The MQTT client of the samples that run on a computer, coreMQTT, pinned. 2.3.1 speaks MQTT 3.1.1 (coreMQTT 5 speaks
# only MQTT 5). Sets iof_coremqtt_sources and iof_coremqtt_includes. SOURCE_SUBDIR names a
# folder that does not exist, so this only downloads it.
include(${CMAKE_CURRENT_LIST_DIR}/../../../../download.cmake)
iof_fetch_declare(coremqtt
  URL https://github.com/FreeRTOS/coreMQTT/archive/refs/tags/v2.3.1.tar.gz
  URL_HASH SHA256=b8e95044e6ef8381610949b7fe546c5ddf4e52989ce9938209d5dd5f3371b5d7
  SOURCE_SUBDIR none
  DOWNLOAD_EXTRACT_TIMESTAMP TRUE)
FetchContent_MakeAvailable(coremqtt)
include(${coremqtt_SOURCE_DIR}/mqttFilePaths.cmake)
set(iof_coremqtt_sources ${MQTT_SOURCES} ${MQTT_SERIALIZER_SOURCES})
set(iof_coremqtt_includes ${MQTT_INCLUDE_PUBLIC_DIRS})
