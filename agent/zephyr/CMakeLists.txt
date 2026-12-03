if(CONFIG_IOF)
  zephyr_library_named(iof)
  include(${CMAKE_CURRENT_LIST_DIR}/../core/sources.cmake)
  zephyr_library_sources(${IOF_CORE_SOURCES} src/platform.c)
  zephyr_include_directories(include ${CMAKE_CURRENT_LIST_DIR}/../core/include)
  # PSA Crypto's headers, which only reach a library that links mbedTLS.
  zephyr_library_link_libraries(mbedTLS)

  # These settings have no default, because the right value depends on the product.
  set(settings IOF_RETAINED_SIZE IOF_RECEIVE_BUFFER_SIZE IOF_SET_SLOT_SIZE IOF_SET_PIECE_SIZE)
  if(NOT CONFIG_IOF_CONTACT_LIMIT_NEVER)
    list(APPEND settings IOF_CONTACT_LIMIT_S IOF_CONTACT_SAVE_S)
  endif()
  foreach(setting ${settings})
    if(NOT "${CONFIG_${setting}}" MATCHES "^[1-9][0-9]*$")
      message(FATAL_ERROR "Set CONFIG_${setting} to a whole number above 0: IoF has no default for it (see agent/zephyr/Kconfig)")
    endif()
  endforeach()

  # Kconfig settings become the core's build settings (design: agent v1).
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
  if(CONFIG_IOF_READ_MARKS_IN_FLASH)
    zephyr_compile_definitions(IOF_READ_MARKS_IN_FLASH)
  endif()
endif()
