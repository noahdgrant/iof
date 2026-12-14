# The agent core as the ESP-IDF component "iof", with the ESP-IDF platform layer, the
# FreeRTOS transport (design/esp-idf.md) and, with CONFIG_IOF_MQTT or CONFIG_IOF_BLE, the
# MQTT and BLE transports (design/transports.md). ESP-IDF names a component after its folder.
# The core, the chip layer and the transports are built from their own folders, unchanged: in
# the package of the ESP Component Registry from the copy in its agent/ folder
# (scripts/pack-esp-idf-component.sh), and in a checkout of the repository from agent/.
set(iof_agent ${CMAKE_CURRENT_LIST_DIR}/agent)
if(NOT EXISTS ${iof_agent}/core/sources.cmake)
  set(iof_agent ${CMAKE_CURRENT_LIST_DIR}/../../..)
endif()
include(${iof_agent}/core/sources.cmake)

# These settings have no default, because the right value depends on the product.
set(iof_settings IOF_RETAINED_SIZE IOF_STORE_RECORD_MAX IOF_RECEIVE_BUFFER_SIZE
  IOF_SET_SLOT_SIZE IOF_SET_PIECE_SIZE IOF_TRANSPORT_TASK_STACK IOF_TRANSPORT_TICK_S
  IOF_REPORT_SIZE)
if(NOT CONFIG_IOF_CONTACT_LIMIT_NEVER)
  list(APPEND iof_settings IOF_CONTACT_LIMIT_S IOF_CONTACT_SAVE_S)
endif()
if(CONFIG_IOF_BLE)
  list(APPEND iof_settings IOF_BLE_TASK_STACK IOF_BLE_REPORT_SIZE)
endif()
# idf.py reads every component's CMakeLists.txt twice, once only to learn what each
# requires, when the project's settings are not read yet.
if(NOT CMAKE_BUILD_EARLY_EXPANSION)
  foreach(setting ${iof_settings})
    if(NOT "${CONFIG_${setting}}" MATCHES "^[1-9][0-9]*$")
      message(FATAL_ERROR "Set CONFIG_${setting} to a whole number above 0: IoF has no default for it (see the iof component's Kconfig)")
    endif()
  endforeach()
  if(NOT CONFIG_IOF_FLAGS_HEADER AND NOT CONFIG_IOF_FLAGS_DIR)
    message(FATAL_ERROR "Set CONFIG_IOF_FLAGS_DIR to the folder of the firmware's flag files, or CONFIG_IOF_FLAGS_HEADER to its flag header: IoF has no default for either (see the iof component's Kconfig)")
  endif()
  if(CONFIG_IOF_FLAGS_HEADER AND CONFIG_IOF_FLAGS_DIR)
    message(FATAL_ERROR "Set only one of CONFIG_IOF_FLAGS_DIR and CONFIG_IOF_FLAGS_HEADER")
  endif()
  if(CONFIG_IOF_BLE AND NOT CONFIG_BT_NIMBLE_ENABLED)
    message(FATAL_ERROR "CONFIG_IOF_BLE needs CONFIG_BT_ENABLED and CONFIG_BT_NIMBLE_ENABLED: Bluedroid is not supported")
  endif()
  math(EXPR iof_retained_remainder "${CONFIG_IOF_RETAINED_SIZE} % 4")
  if(NOT iof_retained_remainder EQUAL 0)
    message(FATAL_ERROR "Set CONFIG_IOF_RETAINED_SIZE to a multiple of 4")
  endif()
endif()

# Not read yet in the early pass, which needs no sources.
set(iof_mqtt_sources)
if(CONFIG_IOF_MQTT)
  set(iof_mqtt_sources ${iof_agent}/core/src/mqtt_link.c ${CMAKE_CURRENT_LIST_DIR}/src/esp_idf_mqtt.c)
endif()
set(iof_ble_sources)
if(CONFIG_IOF_BLE)
  set(iof_ble_sources ${iof_agent}/core/src/ble_link.c ${CMAKE_CURRENT_LIST_DIR}/src/esp_idf_ble.c)
endif()

idf_component_register(
  SRCS ${IOF_CORE_SOURCES} ${iof_mqtt_sources} ${iof_ble_sources}
    ${iof_agent}/ports/chip/src/chip.c
    ${iof_agent}/ports/freertos/src/freertos_transport.c
    ${CMAKE_CURRENT_LIST_DIR}/src/esp_idf_port.c
    ${CMAKE_CURRENT_LIST_DIR}/src/verify.c
  INCLUDE_DIRS include shim ${iof_agent}/core/include ${iof_agent}/ports/chip/include
    ${iof_agent}/ports/freertos/include
  PRIV_INCLUDE_DIRS src
  REQUIRES freertos
  PRIV_REQUIRES nvs_flash esp_timer esp_system mbedtls log)

if(NOT CMAKE_BUILD_EARLY_EXPANSION)
  # The esp-mqtt client, under the name ESP-IDF 5 has it or the registry's from ESP-IDF 6
  # (idf_component.yml). A requirement can't depend on a setting, so it is linked here.
  if(CONFIG_IOF_MQTT)
    idf_component_optional_requires(PUBLIC mqtt espressif__mqtt)
  endif()
  # NimBLE, linked the same way.
  if(CONFIG_IOF_BLE)
    idf_component_optional_requires(PUBLIC bt)
  endif()
  # zcbor, which the core decodes with, as every build of the core outside Zephyr gets it.
  include(${iof_agent}/zcbor.cmake)
  target_link_libraries(${COMPONENT_LIB} PRIVATE zcbor)
  target_compile_definitions(${COMPONENT_LIB} PUBLIC
    IOF_RECEIVE_BUFFER_SIZE=${CONFIG_IOF_RECEIVE_BUFFER_SIZE}
    IOF_SET_SLOT_SIZE=${CONFIG_IOF_SET_SLOT_SIZE}
    IOF_SET_PIECE_SIZE=${CONFIG_IOF_SET_PIECE_SIZE}
    IOF_RETAINED_SIZE=${CONFIG_IOF_RETAINED_SIZE}
    IOF_STORE_RECORD_MAX=${CONFIG_IOF_STORE_RECORD_MAX}
    IOF_FREERTOS_TASK_STACK_WORDS=${CONFIG_IOF_TRANSPORT_TASK_STACK}
    IOF_FREERTOS_TICK_S=${CONFIG_IOF_TRANSPORT_TICK_S}
    IOF_FREERTOS_REPORT_SIZE=${CONFIG_IOF_REPORT_SIZE})
  if(CONFIG_IOF_BLE)
    target_compile_definitions(${COMPONENT_LIB} PRIVATE
      IOF_BLE_TASK_STACK=${CONFIG_IOF_BLE_TASK_STACK}
      IOF_BLE_REPORT_SIZE=${CONFIG_IOF_BLE_REPORT_SIZE})
    if(CONFIG_IOF_BLE_REQUIRE_ENCRYPTION)
      target_compile_definitions(${COMPONENT_LIB} PRIVATE IOF_BLE_REQUIRE_ENCRYPTION)
    endif()
  endif()
  # The firmware's flags: its own header, or the header written from its flag files
  # (design/agent.md).
  if(CONFIG_IOF_FLAGS_DIR)
    include(${iof_agent}/core/iof_flags.cmake)
    get_filename_component(iof_flags_folder "${CONFIG_IOF_FLAGS_DIR}" ABSOLUTE
      BASE_DIR "${PROJECT_DIR}")
    iof_declare_flags(${COMPONENT_LIB} "${iof_flags_folder}")
  else()
    target_compile_definitions(${COMPONENT_LIB} PUBLIC
      "IOF_FLAGS_HEADER=\"${CONFIG_IOF_FLAGS_HEADER}\"")
  endif()
  # The core refuses a negative one, and a condition with no save interval.
  foreach(setting IOF_CONFIRM_AFTER_S IOF_CONFIRM_AFTER_BOOTS IOF_CONFIRM_SAVE_S)
    if(NOT "${CONFIG_${setting}}" MATCHES "^0?$")
      target_compile_definitions(${COMPONENT_LIB} PUBLIC ${setting}=${CONFIG_${setting}})
    endif()
  endforeach()
  if(CONFIG_IOF_CONTACT_LIMIT_NEVER)
    target_compile_definitions(${COMPONENT_LIB} PUBLIC IOF_CONTACT_LIMIT_NEVER)
  else()
    target_compile_definitions(${COMPONENT_LIB} PUBLIC
      IOF_CONTACT_LIMIT_S=${CONFIG_IOF_CONTACT_LIMIT_S}
      IOF_CONTACT_SAVE_S=${CONFIG_IOF_CONTACT_SAVE_S})
  endif()
endif()
