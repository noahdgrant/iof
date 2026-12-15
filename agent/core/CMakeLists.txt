# The firmware that builds the core names its flag header (IOF_FLAGS_HEADER), its
# contact settings and its storage sizes; agent/CMakeLists.txt sets the Linux test build's in iof_test_support.
include(sources.cmake)
add_library(iof_core ${IOF_CORE_SOURCES})
target_include_directories(iof_core PUBLIC include)
target_link_libraries(iof_core PRIVATE zcbor)

# The serial example's framing (connectors/serial/README.md): portable C that the serial
# transports of the ports and samples frame their link with. It is not one of the core's
# sources, so a firmware builds it only beside a transport that uses it.
add_library(iof_serial_frame src/serial_frame.c)
target_include_directories(iof_serial_frame PUBLIC include)

add_executable(serial_frame_test test/serial_frame_test.c)
target_link_libraries(serial_frame_test PRIVATE iof_serial_frame iof_test_support)
add_test(NAME serial_frame COMMAND serial_frame_test)

# The BLE transports' framing and contact rules (design/ble.md): portable C, built only
# beside a transport that uses it, as the serial framing is. Unlike that framing it calls
# the core.
add_library(iof_ble_link src/ble_link.c)
target_link_libraries(iof_ble_link PUBLIC iof_core)

# The MQTT transports' shared rules (design/transports.md), built as the BLE framing is.
add_library(iof_mqtt_link src/mqtt_link.c)
target_link_libraries(iof_mqtt_link PUBLIC iof_core)

# On the real core with no threads library linked. It reaches into src only for
# flag_set_support.h, which builds the sets it sends.
add_executable(core_mqtt_link_test test/mqtt_link_test.c)
target_include_directories(core_mqtt_link_test PRIVATE src)
target_compile_options(core_mqtt_link_test PRIVATE -Wno-unused-function)
target_link_libraries(core_mqtt_link_test PRIVATE iof_mqtt_link iof_test_support)
add_test(NAME core_mqtt_link COMMAND core_mqtt_link_test)

add_executable(core_platform_test test/platform_test.c)
target_link_libraries(core_platform_test PRIVATE iof_core iof_test_support)
add_test(NAME core_platform COMMAND core_platform_test)

add_executable(core_read_before_init_test test/read_before_init_test.c)
target_link_libraries(core_read_before_init_test PRIVATE iof_core iof_test_support)
add_test(NAME core_read_before_init COMMAND core_read_before_init_test)

add_executable(core_firmware_interface_test test/firmware_interface_test.c)
target_link_libraries(core_firmware_interface_test PRIVATE iof_core iof_test_platform iof_test_support)
add_test(NAME core_firmware_interface COMMAND core_firmware_interface_test)

# The flag state machine, through the firmware interface and iof_core_receive. It
# reaches into src only for flag_set_support.h, which builds the sets it sends.
add_executable(core_state_test test/state_test.c)
target_include_directories(core_state_test PRIVATE src)
# It signs with cose_wrap and checks signatures with its own stand-in, which accepts
# every one unless a test says otherwise. The stand-in runs on the test platform's
# context, so flag_set_support.h's fake signature check, which needs its own, is unused.
target_compile_options(core_state_test PRIVATE -Wno-unused-function)
target_link_libraries(core_state_test PRIVATE iof_core iof_test_platform iof_test_support)
add_test(NAME core_state COMMAND core_state_test)

# The same test under the firmware developer's other settings: a shorter save interval,
# which writes flash more often (IOF-129), "never" (IOF-31), and read marks kept in
# flash, for a chip that clears memory on a watchdog reset (IOF-25, IOF-133). Each build
# compiles the core and the test platform (and the POSIX port's signature check) again, as
# the settings differ from those that iof_core and iof_test_support carry.
find_package(OpenSSL 3 REQUIRED COMPONENTS Crypto)
find_package(Threads REQUIRED)
foreach(build "save_10;IOF_CONTACT_LIMIT_S=60;IOF_CONTACT_SAVE_S=10" "never;IOF_CONTACT_LIMIT_NEVER"
    "marks_in_flash;IOF_CONTACT_LIMIT_S=60;IOF_CONTACT_SAVE_S=59;IOF_READ_MARKS_IN_FLASH")
  list(POP_FRONT build name)
  add_executable(core_state_${name}_test test/state_test.c ${IOF_CORE_SOURCES}
    ${CMAKE_CURRENT_SOURCE_DIR}/../test-support/platform/src/test_platform.c
    ${CMAKE_CURRENT_SOURCE_DIR}/../ports/posix/src/posix_port.c)
  target_include_directories(core_state_${name}_test PRIVATE include src test ../test-support
    ${CMAKE_CURRENT_SOURCE_DIR}/../test-support/platform/include
    ${CMAKE_CURRENT_SOURCE_DIR}/../ports/posix/include)
  target_compile_definitions(core_state_${name}_test PRIVATE
    ${IOF_TEST_FLAGS_HEADER} ${IOF_TEST_STORAGE} ${build})
  target_compile_options(core_state_${name}_test PRIVATE -Wno-unused-function)
  target_link_libraries(core_state_${name}_test PRIVATE zcbor OpenSSL::Crypto Threads::Threads)
  add_test(NAME core_state_${name} COMMAND core_state_${name}_test)
endforeach()

# A header that lists two flags with one identifier (IOF-253).
add_executable(core_flag_collision_test test/flag_collision_test.c ${IOF_CORE_SOURCES}
  ${CMAKE_CURRENT_SOURCE_DIR}/../test-support/platform/src/test_platform.c
  ${CMAKE_CURRENT_SOURCE_DIR}/../ports/posix/src/posix_port.c)
target_include_directories(core_flag_collision_test PRIVATE include src test test/firmware
  ../test-support
  ${CMAKE_CURRENT_SOURCE_DIR}/../test-support/platform/include
  ${CMAKE_CURRENT_SOURCE_DIR}/../ports/posix/include)
target_compile_definitions(core_flag_collision_test PRIVATE
  "IOF_FLAGS_HEADER=\"colliding_flags.h\"" ${IOF_TEST_CONTACT} ${IOF_TEST_STORAGE})
target_link_libraries(core_flag_collision_test PRIVATE zcbor OpenSSL::Crypto Threads::Threads)
add_test(NAME core_flag_collision COMMAND core_flag_collision_test)

# The BLE link's rules on the core, built again under flags that the shared vector
# signed-flag-set/ok-large lists, and storage sizes that hold it.
add_executable(core_ble_link_test test/ble_link_test.c src/ble_link.c ${IOF_CORE_SOURCES}
  ${CMAKE_CURRENT_SOURCE_DIR}/../test-support/platform/src/test_platform.c
  ${CMAKE_CURRENT_SOURCE_DIR}/../ports/posix/src/posix_port.c)
target_include_directories(core_ble_link_test PRIVATE include test/firmware ../test-support
  ${CMAKE_CURRENT_SOURCE_DIR}/../test-support/platform/include
  ${CMAKE_CURRENT_SOURCE_DIR}/../ports/posix/include)
target_compile_definitions(core_ble_link_test PRIVATE
  "IOF_FLAGS_HEADER=\"large_flags.h\"" IOF_CONTACT_LIMIT_S=3600 IOF_CONTACT_SAVE_S=600
  IOF_SET_SLOT_SIZE=1024 IOF_SET_PIECE_SIZE=256 IOF_RECEIVE_BUFFER_SIZE=512)
target_link_libraries(core_ble_link_test PRIVATE zcbor OpenSSL::Crypto Threads::Threads)
add_test(NAME core_ble_link COMMAND core_ble_link_test
  ${CMAKE_CURRENT_SOURCE_DIR}/../../protocol/vectors)

# Confirming by condition, with flags declared as files that state one: alone, with a
# condition for every flag too, with a contact limit, and with read marks in flash.
include(iof_flags.cmake)
foreach(build "alone;IOF_CONTACT_LIMIT_NEVER"
    "all_flags;IOF_CONTACT_LIMIT_NEVER;IOF_CONFIRM_AFTER_S=500;IOF_CONFIRM_AFTER_BOOTS=3"
    "contact_limit;IOF_CONTACT_LIMIT_S=60;IOF_CONTACT_SAVE_S=59"
    "marks_in_flash;IOF_CONTACT_LIMIT_NEVER;IOF_READ_MARKS_IN_FLASH")
  list(POP_FRONT build name)
  set(test core_confirm_${name}_test)
  add_executable(${test} test/confirm_test.c ${IOF_CORE_SOURCES}
    ${CMAKE_CURRENT_SOURCE_DIR}/../test-support/platform/src/test_platform.c
    ${CMAKE_CURRENT_SOURCE_DIR}/../ports/posix/src/posix_port.c)
  target_include_directories(${test} PRIVATE include src test ../test-support
    ${CMAKE_CURRENT_SOURCE_DIR}/../test-support/platform/include
    ${CMAKE_CURRENT_SOURCE_DIR}/../ports/posix/include)
  iof_declare_flags(${test} ${CMAKE_CURRENT_SOURCE_DIR}/test/firmware/confirm-files)
  target_compile_definitions(${test} PRIVATE
    IOF_SET_SLOT_SIZE=256 IOF_SET_PIECE_SIZE=64 IOF_RECEIVE_BUFFER_SIZE=512
    IOF_CONFIRM_SAVE_S=10 ${build})
  target_compile_options(${test} PRIVATE -Wno-unused-function)
  target_link_libraries(${test} PRIVATE zcbor OpenSSL::Crypto Threads::Threads)
  add_test(NAME core_confirm_${name} COMMAND ${test})
endforeach()

# Reports through the transport's calls, against the shared report vectors.
add_executable(core_report_test test/report_test.c)
target_include_directories(core_report_test PRIVATE src)
target_compile_options(core_report_test PRIVATE -Wno-unused-function)
target_link_libraries(core_report_test PRIVATE iof_core iof_test_platform iof_test_support)
add_test(NAME core_report COMMAND core_report_test
  ${CMAKE_CURRENT_SOURCE_DIR}/../../protocol/vectors/report)

# The flag set check (src/flag_set.h is inside the core, so its tests reach into src).
set(iof_protocol ${CMAKE_CURRENT_SOURCE_DIR}/../../protocol)
set(iof_vectors ${iof_protocol}/vectors)
add_executable(core_flag_set_test test/flag_set_test.c)
target_include_directories(core_flag_set_test PRIVATE src)
target_link_libraries(core_flag_set_test PRIVATE iof_core iof_test_support)
add_test(NAME core_flag_set COMMAND core_flag_set_test ${iof_protocol}/iof.cddl)

# Storage, on the test platform's store, which can cut the power at any write. The test
# also links store.c built under other sizes, as after a firmware update that changes them,
# and built with read marks in flash, which bounds the declared flags.
add_executable(core_store_test test/store_test.c)
foreach(build "small_buffer;256;64;128" "large_pieces;256;96;512"
    "marks_in_flash;256;64;512;IOF_READ_MARKS_IN_FLASH")
  list(POP_FRONT build name slot piece buffer)
  add_library(store_${name} OBJECT test/store_build.c)
  target_include_directories(store_${name} PRIVATE src test include)
  target_compile_definitions(store_${name} PRIVATE
    BUILD_NAME=${name} BUILD_SLOT=${slot} BUILD_PIECE=${piece} BUILD_BUFFER=${buffer} ${build})
  target_link_libraries(store_${name} PRIVATE iof_test_support)
  target_sources(core_store_test PRIVATE $<TARGET_OBJECTS:store_${name}>)
endforeach()
target_include_directories(core_store_test PRIVATE src test)
target_link_libraries(core_store_test PRIVATE iof_core iof_test_platform iof_test_support)
add_test(NAME core_store COMMAND core_store_test)

# The receive buffer is the firmware developer's RAM setting: two settings, two sizes (IOF-52).
find_program(IOF_SIZE NAMES size REQUIRED)
set(iof_ram_flags ${IOF_TEST_STORAGE})
list(FILTER iof_ram_flags EXCLUDE REGEX "^IOF_RECEIVE_BUFFER_SIZE=")
list(TRANSFORM iof_ram_flags PREPEND -D)
add_test(NAME build_receive_buffer_sets_ram COMMAND ${CMAKE_COMMAND}
  -DCC=${CMAKE_C_COMPILER} -DSIZE=${IOF_SIZE} -DSRC=${CMAKE_CURRENT_SOURCE_DIR}/src/store.c
  "-DINCLUDES=-I${CMAKE_CURRENT_SOURCE_DIR}/include;-I${CMAKE_CURRENT_SOURCE_DIR}/src"
  "-DFLAGS=${iof_ram_flags}" -DOUT=${CMAKE_CURRENT_BINARY_DIR}
  -P ${CMAKE_CURRENT_SOURCE_DIR}/test/ram_use.cmake)

# Each shared vector is its own test, so a failure names the vector.
add_executable(core_flag_set_vector_test test/flag_set_vector_test.c)
target_include_directories(core_flag_set_vector_test PRIVATE src)
target_link_libraries(core_flag_set_vector_test PRIVATE iof_core iof_test_platform iof_test_support)
file(GLOB iof_signed_vectors ${iof_vectors}/signed-flag-set/*.hex)
file(GLOB iof_payload_vectors ${iof_vectors}/flag-set/*.hex)
foreach(vector ${iof_signed_vectors})
  get_filename_component(name ${vector} NAME_WE)
  add_test(NAME vector_signed_flag_set_${name}
    COMMAND core_flag_set_vector_test ${vector} ${iof_vectors}/keys)
endforeach()
foreach(vector ${iof_payload_vectors})
  get_filename_component(name ${vector} NAME_WE)
  add_test(NAME vector_flag_set_${name} COMMAND core_flag_set_vector_test ${vector})
endforeach()

# Build tests: each compiles firmware or the core with given settings, and either
# must build or must fail with the message named (IOF-31, IOF-106, IOF-130, IOF-131).
set(iof_build_flags -std=c99 -Wall -Wextra -Werror
    -I${CMAKE_CURRENT_SOURCE_DIR}/include -I${CMAKE_CURRENT_SOURCE_DIR}/test/firmware
    -I${CMAKE_CURRENT_SOURCE_DIR}/../test-support)
set(iof_core_src ${CMAKE_CURRENT_SOURCE_DIR}/src/iof.c)
set(iof_firmware ${CMAKE_CURRENT_SOURCE_DIR}/test/firmware)
set(iof_test_flags -D${IOF_TEST_FLAGS_HEADER})
list(TRANSFORM IOF_TEST_CONTACT PREPEND -D OUTPUT_VARIABLE iof_contact)
list(TRANSFORM IOF_TEST_STORAGE PREPEND -D OUTPUT_VARIABLE iof_storage)

# iof_build_test(<name> <error regex, or "" to require a build> <compiler args>...)
function(iof_build_test name fails_with)
  add_test(NAME build_${name} COMMAND ${CMAKE_C_COMPILER} ${iof_build_flags} ${ARGN})
  if(fails_with)
    set_tests_properties(build_${name} PROPERTIES PASS_REGULAR_EXPRESSION "${fails_with}")
  endif()
endfunction()

iof_build_test(contact_limit "" -fsyntax-only ${iof_test_flags} ${iof_contact} ${iof_core_src})
iof_build_test(contact_never "" -fsyntax-only ${iof_test_flags} -DIOF_CONTACT_LIMIT_NEVER ${iof_core_src})
iof_build_test(no_contact_limit "#error \"Define IOF_CONTACT_LIMIT_S"
  -fsyntax-only ${iof_test_flags} ${iof_core_src})
iof_build_test(both_contact_limits "#error \"Define only one of IOF_CONTACT_LIMIT_S"
  -fsyntax-only ${iof_test_flags} ${iof_contact} -DIOF_CONTACT_LIMIT_NEVER ${iof_core_src})
iof_build_test(no_contact_save "#error \"Define IOF_CONTACT_SAVE_S"
  -fsyntax-only ${iof_test_flags} -DIOF_CONTACT_LIMIT_S=60 ${iof_core_src})
iof_build_test(contact_save_at_limit "#error \"IOF_CONTACT_SAVE_S must be shorter"
  -fsyntax-only ${iof_test_flags} -DIOF_CONTACT_LIMIT_S=60 -DIOF_CONTACT_SAVE_S=60 ${iof_core_src})
iof_build_test(contact_limit_zero "#error \"IOF_CONTACT_LIMIT_S must be more than 0"
  -fsyntax-only ${iof_test_flags} -DIOF_CONTACT_LIMIT_S=0 -DIOF_CONTACT_SAVE_S=-1 ${iof_core_src})
iof_build_test(contact_save_zero "#error \"IOF_CONTACT_SAVE_S must be more than 0"
  -fsyntax-only ${iof_test_flags} -DIOF_CONTACT_LIMIT_S=60 -DIOF_CONTACT_SAVE_S=0 ${iof_core_src})
# A condition to confirm on, for one flag, for all or for none (IOF-292). IoF has no
# default, and what it counts is saved at an interval the firmware developer sets.
iof_flags_generate(${iof_firmware}/confirm-files ${CMAKE_CURRENT_BINARY_DIR}/confirm-files/iof_flags.h)
set(iof_one_condition -fsyntax-only "-DIOF_FLAGS_HEADER=\"iof_flags.h\""
  -I${CMAKE_CURRENT_BINARY_DIR}/confirm-files ${iof_contact} ${iof_core_src})
iof_build_test(condition_for_one_flag "" -DIOF_CONFIRM_SAVE_S=10 ${iof_one_condition})
iof_build_test(condition_for_one_flag_without_save "#error \"Define IOF_CONFIRM_SAVE_S"
  ${iof_one_condition})
set(iof_all_condition -fsyntax-only ${iof_test_flags} ${iof_contact} ${iof_core_src})
iof_build_test(condition_for_all_flags "" -DIOF_CONFIRM_AFTER_S=10 -DIOF_CONFIRM_AFTER_BOOTS=2
  -DIOF_CONFIRM_SAVE_S=10 ${iof_all_condition})
iof_build_test(condition_for_all_flags_without_save "#error \"Define IOF_CONFIRM_SAVE_S"
  -DIOF_CONFIRM_AFTER_BOOTS=2 ${iof_all_condition})
iof_build_test(confirm_save_zero "#error \"IOF_CONFIRM_SAVE_S must be more than 0"
  -DIOF_CONFIRM_AFTER_S=10 -DIOF_CONFIRM_SAVE_S=0 ${iof_all_condition})
iof_build_test(confirm_after_zero_seconds "#error \"IOF_CONFIRM_AFTER_S must be more than 0"
  -DIOF_CONFIRM_AFTER_S=0 -DIOF_CONFIRM_SAVE_S=10 ${iof_all_condition})
iof_build_test(confirm_after_zero_boots "#error \"IOF_CONFIRM_AFTER_BOOTS must be more than 0"
  -DIOF_CONFIRM_AFTER_BOOTS=0 -DIOF_CONFIRM_SAVE_S=10 ${iof_all_condition})
# For none: every other build test and core build states no condition and no interval.

iof_build_test(no_flags_header "#error \"Define IOF_FLAGS_HEADER"
  -fsyntax-only ${iof_contact} ${iof_core_src})

set(iof_store_src ${CMAKE_CURRENT_SOURCE_DIR}/src/store.c)
iof_build_test(storage_sizes "" -fsyntax-only ${iof_storage} ${iof_store_src})
iof_build_test(no_storage_sizes "#error \"Define IOF_SET_SLOT_SIZE, IOF_SET_PIECE_SIZE and IOF_RECEIVE_BUFFER_SIZE"
  -fsyntax-only -DIOF_SET_SLOT_SIZE=256 -DIOF_SET_PIECE_SIZE=64 ${iof_store_src})
iof_build_test(storage_size_zero "#error \"IOF_SET_SLOT_SIZE, IOF_SET_PIECE_SIZE and IOF_RECEIVE_BUFFER_SIZE must be more than 0"
  -fsyntax-only ${iof_storage} -UIOF_SET_PIECE_SIZE -DIOF_SET_PIECE_SIZE=0 ${iof_store_src})
iof_build_test(slot_too_many_pieces "#error \"A slot of IOF_SET_SLOT_SIZE bytes needs more than 12288 pieces"
  -fsyntax-only -DIOF_SET_SLOT_SIZE=12289 -DIOF_SET_PIECE_SIZE=1 -DIOF_RECEIVE_BUFFER_SIZE=1 ${iof_store_src})

iof_build_test(declared_flag "" -fsyntax-only ${iof_test_flags} -DFLAG=IOF_FLAG_NEW_FILTER
  ${iof_firmware}/reads_flag.c)
# Flags declared as files (design/agent.md): the header the generator writes from a
# folder builds, a restart flag in it is a restart flag, and each refusal is tested.
set(iof_flag_files_out ${CMAKE_CURRENT_BINARY_DIR}/flag-files)
iof_flags_generate(${iof_firmware}/flag-files ${iof_flag_files_out}/iof_flags.h)
iof_build_test(flag_files "" -fsyntax-only "-DIOF_FLAGS_HEADER=\"iof_flags.h\""
  -I${iof_flag_files_out} -DFLAG=IOF_FLAG_NEW_MODEM ${iof_firmware}/reads_flag.c)
iof_build_test(flag_files_undeclared
  "undeclared[^\n]*IOF_FLAG_NEW_FILTRE|IOF_FLAG_NEW_FILTRE[^\n]*undeclared"
  -fsyntax-only "-DIOF_FLAGS_HEADER=\"iof_flags.h\"" -I${iof_flag_files_out}
  -DFLAG=IOF_FLAG_NEW_FILTRE ${iof_firmware}/reads_flag.c)
add_test(NAME flags_files COMMAND ${CMAKE_COMMAND}
  -DGENERATOR=${CMAKE_CURRENT_SOURCE_DIR}/iof_flags.cmake
  -DWORK=${CMAKE_CURRENT_BINARY_DIR}/flags-files-test
  -P ${CMAKE_CURRENT_SOURCE_DIR}/test/flags_files.cmake)
find_program(IOF_GIT git REQUIRED)
add_test(NAME flags_merge COMMAND ${CMAKE_CURRENT_SOURCE_DIR}/test/flags_merge.sh
  ${CMAKE_CURRENT_SOURCE_DIR}/iof_flags.cmake)

iof_build_test(undeclared_flag "undeclared[^\n]*IOF_FLAG_NEW_FILTRE|IOF_FLAG_NEW_FILTRE[^\n]*undeclared"
  -fsyntax-only ${iof_test_flags} -DFLAG=IOF_FLAG_NEW_FILTRE ${iof_firmware}/reads_flag.c)

# Firmware links often drop unused sections or optimise across files. A restart flag
# without a handler must fail to link under each, and live flags must still link (IOF-106).
# iof_link_tests(<name> <compiler args>...)
function(iof_link_tests link)
  # The core decodes with zcbor, so a firmware build of it links the zcbor library
  # that agent/CMakeLists.txt builds, after the core's sources.
  set(src ${IOF_CORE_SOURCES} ${iof_firmware}/no_restart_handler.c
    -I${zcbor_SOURCE_DIR}/include $<TARGET_FILE:zcbor>)
  iof_build_test(live_flags_without_handler_${link} "" ${ARGN}
    "-DIOF_FLAGS_HEADER=\"live_flags.h\"" ${iof_contact} ${iof_storage} ${src}
    -o ${CMAKE_CURRENT_BINARY_DIR}/live_flags_without_handler_${link})
  iof_build_test(restart_flag_without_handler_${link}
    "undefined (reference to|symbol:) [^\n]?iof_app_restart_pending"
    ${ARGN} ${iof_test_flags} ${iof_contact} ${iof_storage} ${src}
    -o ${CMAKE_CURRENT_BINARY_DIR}/restart_flag_without_handler_${link})
endfunction()

iof_link_tests(plain)
iof_link_tests(gc_sections -Os -ffunction-sections -fdata-sections -Wl,--gc-sections)
iof_link_tests(lto -O2 -flto)
