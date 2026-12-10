# The program scripts/footprint.sh nuttx measures (IOF-288): with the agent off it prints
# a line, and with it on it also starts the agent on the POSIX layer. This directory is
# linked into apps/external of a NuttX apps tree (scripts/nuttx-lib.sh).
if(CONFIG_IOF_FOOTPRINT)
  # This directory is linked into the apps tree, so resolve the link before going up.
  get_filename_component(here ${CMAKE_CURRENT_LIST_DIR} REALPATH)
  set(definitions)
  set(includes ${here}/../common ${here}/../src)
  if(CONFIG_IOF_FOOTPRINT_AGENT)
    include(${here}/../../../agent/ports/nuttx/sources.cmake)
    set(definitions IOF_AGENT IOF_POSIX_MBEDTLS "IOF_FLAGS_HEADER=\"app_flags.h\""
      IOF_CONTACT_LIMIT_S=3600 IOF_CONTACT_SAVE_S=600
      IOF_SET_SLOT_SIZE=${CONFIG_IOF_FOOTPRINT_SLOT} IOF_SET_PIECE_SIZE=256
      IOF_RECEIVE_BUFFER_SIZE=${CONFIG_IOF_FOOTPRINT_SLOT})
    if(CONFIG_IOF_FOOTPRINT_TIME)
      list(APPEND definitions IOF_TIME)
    endif()
    list(APPEND includes ${IOF_NUTTX_INCLUDES})
    # The transports are the firmware's choice, and are not measured.
    list(REMOVE_ITEM IOF_NUTTX_SOURCES ${IOF_AGENT_DIR}/ports/posix/src/mqtt.c)
    nuttx_add_library(iof_footprint_agent)
    target_sources(iof_footprint_agent PRIVATE ${IOF_NUTTX_SOURCES})
    target_include_directories(iof_footprint_agent PRIVATE ${includes})
    target_compile_definitions(iof_footprint_agent PRIVATE ${definitions})
    target_link_libraries(iof_footprint_agent PUBLIC mbedtls)
    set(depends DEPENDS iof_footprint_agent)
  endif()
  # On the board, what NuttX lacks there is the firmware's own board glue, in both builds.
  set(board_sources)
  if(CONFIG_ARCH_BOARD_STM32L476VG_DISCO)
    set(board ${here}/../../../agent/ports/nuttx/stm32l476vg-disco)
    set(board_sources ${board}/board.c)
    list(APPEND includes ${board} ${here}/../../../agent/ports/posix/include
      ${here}/../../../agent/core/include)
    list(APPEND definitions IOF_BOARD)
  endif()
  nuttx_add_application(
    NAME iof_footprint
    STACKSIZE 16384
    SRCS main.c ${board_sources}
    INCLUDE_DIRECTORIES ${includes}
    DEFINITIONS ${definitions}
    ${depends})
endif()
