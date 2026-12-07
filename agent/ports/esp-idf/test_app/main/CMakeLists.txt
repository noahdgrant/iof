idf_component_register(SRCS test_main.c PRIV_REQUIRES iof nvs_flash esp_system esp_timer)
# Every file that includes iof/iof.h includes the flag header, CONFIG_IOF_FLAGS_HEADER.
idf_component_get_property(iof_lib iof COMPONENT_LIB)
target_include_directories(${iof_lib} PUBLIC ${CMAKE_CURRENT_LIST_DIR})
