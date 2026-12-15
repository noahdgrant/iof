/* The ESP-IDF layer of the agent (design/esp-idf.md; IOF-61): the chip struct of
 * iof/chip.h filled in from ESP-IDF's own storage, reset reason and mbedTLS, and joined
 * with FreeRTOS's lock and the high-resolution timer into the core's platform interface.
 * The task the transports use is the one for any FreeRTOS kernel (iof/freertos_task.h),
 * built into the same component.
 *
 * The firmware developer:
 * - adds the component from the ESP Component Registry,
 *     idf.py add-dependency noahdgrant/iof
 *   or from a checkout of the repository, in the project's CMakeLists.txt before project():
 *     list(APPEND EXTRA_COMPONENT_DIRS <checkout>/agent/ports/esp-idf/iof)
 *   and names "iof" in REQUIRES or PRIV_REQUIRES of each component that uses the agent;
 * - sets the build settings of the component's Kconfig;
 * - declares its flags: either one file for each flag in a folder, named by
 *   CONFIG_IOF_FLAGS_DIR relative to the project (core/iof_flags.cmake says how the files
 *   are named), or a header of its own, named by CONFIG_IOF_FLAGS_HEADER. For a header,
 *   put its folder on the component's public include path, because every file that
 *   includes iof/iof.h includes it. In one component's CMakeLists.txt, after
 *   idf_component_register:
 *     idf_component_get_property(iof_lib iof COMPONENT_LIB)
 *     target_include_directories(${iof_lib} PUBLIC ${CMAKE_CURRENT_LIST_DIR})
 *   For the component from the registry, the first line names noahdgrant__iof, not iof;
 * - calls nvs_flash_init before iof_esp_idf_chip: the layer opens its own namespace in
 *   the default NVS partition and never erases the partition, which holds the
 *   application's data too;
 * - sets CONFIG_ESP_SYSTEM_PANIC to a setting that reboots (the default does), so a
 *   fatal error ends in a reset the crash test reads as a crash, and runs a watchdog
 *   that ends a hang the same way;
 * - provides the firmware interface of iof/iof.h. */
#ifndef IOF_ESP_IDF_H
#define IOF_ESP_IDF_H

#include "iof/chip.h"

/* Fills `chip` from ESP-IDF and opens the layer's NVS namespace, "iof". The members are:
 * - store: one NVS blob per record, whose writes NVS makes atomic across a power cut;
 *   store_record_max is CONFIG_IOF_STORE_RECORD_MAX;
 * - verify_p256: mbedTLS ECDSA over SHA-256;
 * - retained: RTC memory a software, panic or watchdog reset keeps, CONFIG_IOF_RETAINED_SIZE
 *   bytes; on a chip with no RTC memory, such as the ESP32-C2, RAM the startup code does
 *   not clear. A power-on leaves it undefined, which the agent's read marks check for;
 * - reset_was_crash and reset_handled: a boot that ended in a panic, either watchdog, a
 *   CPU lockup or a reason ESP-IDF can't name is a crash, since off is the safe state;
 *   power-on, brownout, the reset pin, esp_restart and deep sleep are not. The layer
 *   notes a crash before app_main, saves it to NVS here, and reports it at every start
 *   until reset_handled. A firmware developer may replace either, and any other member,
 *   before the struct goes to iof_esp_idf_platform (IOF-128); a replacement must also
 *   report a crash until it is handled;
 * - watchdog_reset: abort(), whose panic handler reboots with the panic reason.
 * `chip` must stay valid for as long as the agent runs. Returns 0, IOF_ERR_CONFIG for a
 * null `chip`, or IOF_ERR_STORE when NVS can't be opened, such as before nvs_flash_init, or
 * can't keep an unhandled crash. */
int iof_esp_idf_chip(struct iof_chip *chip);

/* Joins `chip` with FreeRTOS's recursive mutex, which is held in static memory, and
 * esp_timer's seconds since the start. Call once, before iof_init and before another
 * task uses the agent. Returns 0, or IOF_ERR_CONFIG with `platform` zeroed when a
 * required member of `chip` is missing. */
int iof_esp_idf_platform(const struct iof_chip *chip, struct iof_platform *platform);

#endif
