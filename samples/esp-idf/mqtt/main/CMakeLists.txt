idf_component_register(
  SRCS main.c
  INCLUDE_DIRS .
  PRIV_REQUIRES iof mqtt nvs_flash esp_driver_gpio esp_eth esp_event esp_netif esp_wifi
    esp_system esp_hw_support)

# idf.py reads this file once only to learn what the component requires, when there is no
# library yet to set anything on.
if(NOT CMAKE_BUILD_EARLY_EXPANSION)
  # These depend on your broker and network, so the sample has no default for them.
  set(settings SAMPLE_BROKER_URI SAMPLE_TOPIC_ROOT)
  if(CONFIG_SAMPLE_NET_WIFI)
    list(APPEND settings SAMPLE_WIFI_SSID SAMPLE_WIFI_PASSWORD)
  endif()
  foreach(setting ${settings})
    if("${CONFIG_${setting}}" STREQUAL "")
      message(FATAL_ERROR "Set CONFIG_${setting}: it has no default (samples/esp-idf/mqtt/README.md)")
    endif()
  endforeach()
  if(NOT CONFIG_IOF_MQTT)
    message(FATAL_ERROR "Set CONFIG_IOF_MQTT=y: the sample uses the MQTT transport")
  endif()

  # The operator's public key, the 65 bytes of an uncompressed P-256 point, becomes a C
  # initialiser. It has no default: a key anyone knows lets anyone sign flag sets.
  if(NOT IOF_OPERATOR_KEY OR NOT EXISTS "${IOF_OPERATOR_KEY}")
    message(FATAL_ERROR "Set IOF_OPERATOR_KEY to the absolute path of the operator's public "
      "key, 65 bytes (samples/esp-idf/mqtt/README.md)")
  endif()
  set_property(DIRECTORY APPEND PROPERTY CMAKE_CONFIGURE_DEPENDS ${IOF_OPERATOR_KEY})
  file(READ ${IOF_OPERATOR_KEY} hex HEX)
  string(LENGTH "${hex}" digits)
  if(NOT digits EQUAL 130 OR NOT hex MATCHES "^04")
    message(FATAL_ERROR "${IOF_OPERATOR_KEY} is not an uncompressed P-256 point: 65 bytes, "
      "the first 0x04 (samples/esp-idf/mqtt/README.md)")
  endif()
  string(REGEX REPLACE "([0-9a-f][0-9a-f])" "0x\\1," bytes "${hex}")
  file(WRITE ${CMAKE_CURRENT_BINARY_DIR}/generated/operator_key.inc "${bytes}\n")
  target_include_directories(${COMPONENT_LIB} PRIVATE ${CMAKE_CURRENT_BINARY_DIR}/generated)
endif()
