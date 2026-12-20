if(CONFIG_IOF)
  zephyr_library_named(iof)
  include(${CMAKE_CURRENT_LIST_DIR}/../../core/sources.cmake)
  zephyr_library_sources(${IOF_CORE_SOURCES} src/platform.c)
  zephyr_include_directories(include ${CMAKE_CURRENT_LIST_DIR}/../../core/include)
  if(CONFIG_IOF_LWM2M)
    zephyr_library_sources(src/lwm2m.c)
    # A private LwM2M object needs Zephyr's internal LwM2M headers.
    zephyr_library_include_directories(${ZEPHYR_BASE}/subsys/net/lib/lwm2m)
  endif()
  if(CONFIG_IOF_BLE)
    zephyr_library_sources(src/ble.c ${CMAKE_CURRENT_LIST_DIR}/../../core/src/ble_link.c)
  endif()
  if(CONFIG_IOF_MQTT)
    zephyr_library_sources(src/mqtt.c)
  endif()
  if(CONFIG_IOF_MQTT_DOCUMENT)
    zephyr_library_sources(src/document.c)
  endif()
  # The flags, declared as files, become the header IOF_FLAGS_HEADER names (design/agent.md).
  if(CONFIG_IOF_FLAGS_DIR)
    include(${CMAKE_CURRENT_LIST_DIR}/../../core/iof_flags.cmake)
    get_filename_component(iof_flags_folder "${CONFIG_IOF_FLAGS_DIR}" ABSOLUTE
      BASE_DIR "${APPLICATION_SOURCE_DIR}")
    iof_flags_generate("${iof_flags_folder}" ${CMAKE_CURRENT_BINARY_DIR}/iof_flags/iof_flags.h)
    zephyr_include_directories(${CMAKE_CURRENT_BINARY_DIR}/iof_flags)
    zephyr_compile_definitions("IOF_FLAGS_HEADER=\"iof_flags.h\"")
  endif()

  # PSA Crypto's headers, which only reach a library that links mbedTLS.
  zephyr_library_link_libraries(mbedTLS)

  # These settings have no default, because the right value depends on the product.
  set(settings IOF_RETAINED_SIZE IOF_RECEIVE_BUFFER_SIZE IOF_SET_SLOT_SIZE IOF_SET_PIECE_SIZE)
  if(NOT CONFIG_IOF_CONTACT_LIMIT_NEVER)
    list(APPEND settings IOF_CONTACT_LIMIT_S IOF_CONTACT_SAVE_S)
  endif()
  if(CONFIG_IOF_LWM2M)
    list(APPEND settings IOF_LWM2M_OBJECT_ID IOF_LWM2M_REPORT_SIZE)
  endif()
  if(CONFIG_IOF_BLE)
    list(APPEND settings IOF_BLE_REPORT_SIZE)
  endif()
  if(CONFIG_IOF_MQTT)
    list(APPEND settings IOF_MQTT_REPORT_SIZE)
  endif()
  if(CONFIG_IOF_MQTT_SHADOW)
    list(APPEND settings IOF_MQTT_SHADOW_DOCUMENT_SIZE)
  endif()
  if(CONFIG_IOF_MQTT_TWIN)
    list(APPEND settings IOF_MQTT_TWIN_DOCUMENT_SIZE)
  endif()
  foreach(setting ${settings})
    if(NOT "${CONFIG_${setting}}" MATCHES "^[1-9][0-9]*$")
      message(FATAL_ERROR "Set CONFIG_${setting} to a whole number above 0: IoF has no default for it (see agent/ports/zephyr/Kconfig)")
    endif()
  endforeach()
  # LwM2M uses 65535 for no ID.
  if(CONFIG_IOF_LWM2M AND CONFIG_IOF_LWM2M_OBJECT_ID GREATER 65534)
    message(FATAL_ERROR "Set CONFIG_IOF_LWM2M_OBJECT_ID to an LwM2M object ID from 1 to 65534")
  endif()

  # Kconfig settings become the core's build settings (design/agent.md).
  zephyr_compile_definitions(
    IOF_RECEIVE_BUFFER_SIZE=${CONFIG_IOF_RECEIVE_BUFFER_SIZE}
    IOF_SET_SLOT_SIZE=${CONFIG_IOF_SET_SLOT_SIZE}
    IOF_SET_PIECE_SIZE=${CONFIG_IOF_SET_PIECE_SIZE}
  )
  if(CONFIG_IOF_CONTACT_LIMIT_NEVER)
    zephyr_compile_definitions(IOF_CONTACT_LIMIT_NEVER)
  else()
    zephyr_compile_definitions(
      IOF_CONTACT_LIMIT_S=${CONFIG_IOF_CONTACT_LIMIT_S}
      IOF_CONTACT_SAVE_S=${CONFIG_IOF_CONTACT_SAVE_S}
    )
  endif()
  # The core refuses a negative one, and a condition with no save interval.
  foreach(setting IOF_CONFIRM_AFTER_S IOF_CONFIRM_AFTER_BOOTS IOF_CONFIRM_SAVE_S)
    if(NOT "${CONFIG_${setting}}" MATCHES "^0?$")
      zephyr_compile_definitions(${setting}=${CONFIG_${setting}})
    endif()
  endforeach()
  if(CONFIG_IOF_READ_MARKS_IN_FLASH)
    zephyr_compile_definitions(IOF_READ_MARKS_IN_FLASH)
  endif()
endif()
