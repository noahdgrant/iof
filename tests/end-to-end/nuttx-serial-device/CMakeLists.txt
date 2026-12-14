# The device of the serial transport's end-to-end test on NuttX's simulator (IOF-331).
# scripts/test-nuttx-serial.sh links this directory into apps/external of a NuttX apps
# tree. Its flags and the key it trusts are the NuttX sample's.
if(CONFIG_IOF_SERIAL_DEVICE)
  # This directory is linked into the apps tree, so resolve the link before going up.
  get_filename_component(here ${CMAKE_CURRENT_LIST_DIR} REALPATH)
  get_filename_component(iof_root ${here}/../../.. REALPATH)
  set(sample ${iof_root}/samples/nuttx/serial)
  include(${iof_root}/agent/ports/nuttx/sources.cmake)
  include(${iof_root}/agent/core/iof_flags.cmake)
  set(iof_flags_dir ${CMAKE_CURRENT_BINARY_DIR}/iof_flags)
  iof_flags_generate(${sample}/flags ${iof_flags_dir}/iof_flags.h)

  set(iof_settings IOF_POSIX_MBEDTLS "IOF_FLAGS_HEADER=\"iof_flags.h\""
    IOF_CONTACT_LIMIT_S=3600 IOF_CONTACT_SAVE_S=600
    IOF_SET_SLOT_SIZE=1024 IOF_SET_PIECE_SIZE=256 IOF_RECEIVE_BUFFER_SIZE=1024
    IOF_SERIAL_REPORT_SIZE=512)

  nuttx_add_library(iof_device_agent)
  target_sources(iof_device_agent PRIVATE ${IOF_NUTTX_SOURCES} ${IOF_NUTTX_SERIAL_SOURCES})
  target_include_directories(iof_device_agent PRIVATE ${IOF_NUTTX_INCLUDES} ${iof_flags_dir})
  target_compile_definitions(iof_device_agent PRIVATE ${iof_settings})
  target_link_libraries(iof_device_agent PUBLIC mbedtls)

  nuttx_add_application(
    NAME iof_serial_device
    STACKSIZE 16384
    SRCS main.c
    INCLUDE_DIRECTORIES ${IOF_NUTTX_INCLUDES} ${sample}/src ${iof_flags_dir}
    DEFINITIONS ${iof_settings}
    DEPENDS iof_device_agent)
endif()
