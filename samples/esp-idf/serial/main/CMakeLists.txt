idf_component_register(
  SRCS main.c
  INCLUDE_DIRS .
  PRIV_REQUIRES iof nvs_flash esp_driver_gpio esp_driver_uart esp_system esp_hw_support)

# idf.py reads this file once only to learn what the component requires, when there is no
# library yet to set anything on.
if(NOT CMAKE_BUILD_EARLY_EXPANSION)
  # Every file that includes iof/iof.h includes the flag header, CONFIG_IOF_FLAGS_HEADER.
  idf_component_get_property(iof_lib iof COMPONENT_LIB)
  target_include_directories(${iof_lib} PUBLIC ${CMAKE_CURRENT_LIST_DIR})

  # The serial example's transport and framing, from the same checkout as the component.
  idf_component_get_property(iof_dir iof COMPONENT_DIR)
  set(serial ${iof_dir}/../../../examples/serial)
  target_sources(${COMPONENT_LIB} PRIVATE
    ${serial}/freertos/serial.c ${serial}/src/serial_frame.c)
  # shim/ gives the transport's "queue.h" the name ESP-IDF has it under; the component's
  # own shim gives it the other FreeRTOS headers.
  target_include_directories(${COMPONENT_LIB} PRIVATE
    ${serial}/include ${serial}/freertos ${CMAKE_CURRENT_LIST_DIR}/shim)

  # The serial transport's sizes (serial.h); IoF has no default for them.
  target_compile_definitions(${COMPONENT_LIB} PRIVATE
    IOF_SERIAL_TASK_STACK_WORDS=4096 IOF_SERIAL_RX_QUEUE_BYTES=256)

  # The operator's public key, the 65 bytes of an uncompressed P-256 point, becomes a C
  # initialiser. It has no default: a key anyone knows lets anyone sign flag sets.
  if(NOT IOF_OPERATOR_KEY OR NOT EXISTS "${IOF_OPERATOR_KEY}")
    message(FATAL_ERROR "Set IOF_OPERATOR_KEY to the absolute path of the operator's public "
      "key, 65 bytes (samples/esp-idf/serial/README.md)")
  endif()
  set_property(DIRECTORY APPEND PROPERTY CMAKE_CONFIGURE_DEPENDS ${IOF_OPERATOR_KEY})
  file(READ ${IOF_OPERATOR_KEY} hex HEX)
  string(LENGTH "${hex}" digits)
  if(NOT digits EQUAL 130 OR NOT hex MATCHES "^04")
    message(FATAL_ERROR "${IOF_OPERATOR_KEY} is not an uncompressed P-256 point: 65 bytes, "
      "the first 0x04 (samples/esp-idf/serial/README.md)")
  endif()
  string(REGEX REPLACE "([0-9a-f][0-9a-f])" "0x\\1," bytes "${hex}")
  file(WRITE ${CMAKE_CURRENT_BINARY_DIR}/generated/operator_key.inc "${bytes}\n")
  target_include_directories(${COMPONENT_LIB} PRIVATE ${CMAKE_CURRENT_BINARY_DIR}/generated)
endif()
