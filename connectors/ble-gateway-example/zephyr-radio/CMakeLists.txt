cmake_minimum_required(VERSION 3.20.0)
find_package(Zephyr REQUIRED HINTS $ENV{ZEPHYR_BASE})
project(iof_zephyr_gateway)

# These settings have no default, because the right value depends on the product.
foreach(setting IOF_GATEWAY_STEP_TIMEOUT_MS IOF_GATEWAY_MAX_FRAME IOF_GATEWAY_RX_BUFFER_SIZE)
  if(NOT "${CONFIG_${setting}}" MATCHES "^[1-9][0-9]*$")
    message(FATAL_ERROR "Set CONFIG_${setting} to a whole number above 0: the gateway has no default for it (see connectors/ble-gateway-example/zephyr-radio/Kconfig)")
  endif()
endforeach()

target_sources(app PRIVATE src/main.c)
