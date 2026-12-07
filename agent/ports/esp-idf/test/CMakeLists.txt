# The ESP-IDF layer's host test (design: esp-idf v1): the layer's source built against
# stand-ins for ESP-IDF's NVS, reset reason, timer and FreeRTOS mutex, with a fake
# signature check. The mbedTLS calls, and the agent on a real ESP-IDF, are tested by
# test_app and core_test_app, which scripts/check-esp-idf.sh runs on QEMU.
set(esp_idf ${CMAKE_CURRENT_SOURCE_DIR}/../iof)
add_executable(esp_idf_port_test esp_idf_port_test.c esp_stub.c verify_fake.c
  ${esp_idf}/src/esp_idf_port.c)
target_include_directories(esp_idf_port_test PRIVATE ${esp_idf}/include ${esp_idf}/src
  ${CMAKE_CURRENT_SOURCE_DIR} stubs)
target_compile_definitions(esp_idf_port_test PRIVATE IOF_STORE_RECORD_MAX=269 IOF_RETAINED_SIZE=64)
target_link_libraries(esp_idf_port_test PRIVATE iof_chip iof_test_support)
add_test(NAME esp_idf_port COMMAND esp_idf_port_test)

# The layer's build settings have no default: each missing one stops the build.
set(esp_idf_syntax ${CMAKE_C_COMPILER} -std=c99 -fsyntax-only -Wall -Wextra -Werror
  -I${esp_idf}/include -I${esp_idf}/src -I${esp_idf}/../../chip/include
  -I${esp_idf}/../../../core/include -I${CMAKE_CURRENT_SOURCE_DIR}/stubs)
foreach(setting IOF_STORE_RECORD_MAX IOF_RETAINED_SIZE)
  set(settings -DIOF_STORE_RECORD_MAX=269 -DIOF_RETAINED_SIZE=64)
  list(FILTER settings EXCLUDE REGEX "^-D${setting}=")
  string(TOLOWER ${setting} name)
  add_test(NAME build_esp_idf_without_${name}
    COMMAND ${esp_idf_syntax} ${settings} ${esp_idf}/src/esp_idf_port.c)
  set_tests_properties(build_esp_idf_without_${name} PROPERTIES
    PASS_REGULAR_EXPRESSION "#error \"Define ${setting},")
endforeach()
add_test(NAME build_esp_idf_retained_size_of_6
  COMMAND ${esp_idf_syntax} -DIOF_STORE_RECORD_MAX=269 -DIOF_RETAINED_SIZE=6
    ${esp_idf}/src/esp_idf_port.c)
set_tests_properties(build_esp_idf_retained_size_of_6 PROPERTIES
  PASS_REGULAR_EXPRESSION "#error \"IOF_RETAINED_SIZE must be a multiple of 4")
