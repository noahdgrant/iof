# The agent on NuttX on the STM32L476 Discovery kit, taking flag sets from IoF over the
# serial link (IOF-146, IOF-152). The README says how to run it, and
# scripts/build-nuttx-sample.sh links this directory into apps/external of a NuttX apps
# tree and builds it. The board glue is the NuttX port's.
if(CONFIG_IOF_SAMPLE_SERIAL)
  # This directory is linked into the apps tree, so resolve the link before going up.
  get_filename_component(sample ${CMAKE_CURRENT_LIST_DIR} REALPATH)
  get_filename_component(iof_root ${sample}/../../.. REALPATH)
  set(board ${iof_root}/agent/ports/nuttx/stm32l476vg-disco)
  include(${iof_root}/agent/ports/nuttx/sources.cmake)
  # The flags are the files of flags/, written as a header both libraries include.
  include(${iof_root}/agent/core/iof_flags.cmake)
  set(iof_flags_dir ${CMAKE_CURRENT_BINARY_DIR}/iof_flags)
  iof_flags_generate(${sample}/flags ${iof_flags_dir}/iof_flags.h)

  # The firmware names its flags and sets the agent's sizes and its limit on time without
  # server contact; IoF supplies none of them. IOF_POSIX_MBEDTLS has mbedTLS check
  # signatures.
  set(iof_settings IOF_POSIX_MBEDTLS "IOF_FLAGS_HEADER=\"iof_flags.h\""
    IOF_CONTACT_LIMIT_S=3600 IOF_CONTACT_SAVE_S=600
    IOF_SET_SLOT_SIZE=1024 IOF_SET_PIECE_SIZE=256 IOF_RECEIVE_BUFFER_SIZE=1024
    IOF_SERIAL_REPORT_SIZE=512)

  nuttx_add_library(iof_sample_agent)
  target_sources(iof_sample_agent PRIVATE ${IOF_NUTTX_SOURCES}
    ${iof_root}/agent/examples/serial/src/serial_frame.c)
  target_include_directories(iof_sample_agent PRIVATE ${IOF_NUTTX_INCLUDES}
    ${iof_root}/agent/examples/serial/include ${sample}/src ${iof_flags_dir})
  target_compile_definitions(iof_sample_agent PRIVATE ${iof_settings})
  target_link_libraries(iof_sample_agent PUBLIC mbedtls)

  nuttx_add_application(
    NAME iof_sample
    SRCS src/main.c src/serial_link.c ${board}/board.c
    INCLUDE_DIRECTORIES ${IOF_NUTTX_INCLUDES} ${iof_root}/agent/examples/serial/include
                        ${sample}/src ${iof_flags_dir} ${board}
    DEFINITIONS ${iof_settings}
    DEPENDS iof_sample_agent)
endif()
