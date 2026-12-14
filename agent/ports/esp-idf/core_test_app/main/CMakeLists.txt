# One of the core's tests, unchanged, with what it needs from the host build: the test
# platform, in memory, the shared vectors as files and main under another name.
set(agent ${CMAKE_CURRENT_LIST_DIR}/../../../..)
set(core ${agent}/core)
set(protocol ${agent}/../protocol)

# idf.py reads this file once only to learn what the component requires, without the
# command line's settings.
if(NOT CMAKE_BUILD_EARLY_EXPANSION)
  if(NOT IOF_CORE_TEST)
    message(FATAL_ERROR "Name the test: -D IOF_CORE_TEST=state, for state_test.c")
  endif()
  set(test_sources ${core}/test/${IOF_CORE_TEST}_test.c)

  # The store test also links store.c as other builds have it (core/CMakeLists.txt).
  if(IOF_CORE_TEST STREQUAL "store")
    foreach(build "small_buffer;256;64;128" "large_pieces;256;96;512"
        "marks_in_flash;256;64;512;IOF_READ_MARKS_IN_FLASH")
      list(POP_FRONT build name slot piece buffer)
      set(source "#define BUILD_NAME ${name}\n#define BUILD_SLOT ${slot}\n")
      string(APPEND source "#define BUILD_PIECE ${piece}\n#define BUILD_BUFFER ${buffer}\n")
      if(build)
        string(APPEND source "#define ${build}\n")
      endif()
      string(APPEND source "#include \"store_build.c\"\n")
      file(CONFIGURE OUTPUT ${CMAKE_CURRENT_BINARY_DIR}/store_${name}.c CONTENT "${source}" @ONLY)
      list(APPEND test_sources ${CMAKE_CURRENT_BINARY_DIR}/store_${name}.c)
    endforeach()
  endif()

  # The files the tests open, held in the app, and how main is called.
  file(GLOB vectors RELATIVE ${protocol}/vectors ${protocol}/vectors/*/*.hex)
  list(SORT vectors)
  set(files "")
  set(table "")
  set(index 0)
  foreach(name iof.cddl ${vectors})
    if(name STREQUAL "iof.cddl")
      set(path ${protocol}/${name})
    else()
      set(path ${protocol}/vectors/${name})
    endif()
    set_property(DIRECTORY APPEND PROPERTY CMAKE_CONFIGURE_DEPENDS ${path})
    file(READ ${path} hex HEX)
    string(REGEX REPLACE "([0-9a-f][0-9a-f])" "0x\\1," bytes "${hex}")
    string(APPEND files "static const unsigned char file_${index}[] = {${bytes}};\n")
    string(APPEND table "    {\"${name}\", file_${index}, sizeof file_${index}},\n")
    math(EXPR index "${index} + 1")
  endforeach()

  if(IOF_CORE_TEST STREQUAL "flag_set_vector")
    set(run "int iof_test_main(int, char **);\nstatic int run_test(void)\n{\n    int failed = 0;\n")
    foreach(name ${vectors})
      if(name MATCHES "^signed-flag-set/")
        string(APPEND run "    failed |= iof_test_main(3, (char *[]){\"t\", \"${name}\", \"keys\", 0});\n")
      elseif(name MATCHES "^flag-set/")
        string(APPEND run "    failed |= iof_test_main(2, (char *[]){\"t\", \"${name}\", 0});\n")
      endif()
    endforeach()
    string(APPEND run "    return failed;\n}\n")
  elseif(IOF_CORE_TEST STREQUAL "flag_set" OR IOF_CORE_TEST STREQUAL "report")
    if(IOF_CORE_TEST STREQUAL "flag_set")
      set(argument iof.cddl)
    else()
      set(argument report)
    endif()
    set(run "int iof_test_main(int, char **);\nstatic int run_test(void)\n{\n    return iof_test_main(2, (char *[]){\"t\", \"${argument}\", 0});\n}\n")
  else()
    set(run "int iof_test_main(void);\nstatic int run_test(void)\n{\n    return iof_test_main();\n}\n")
  endif()
  file(CONFIGURE OUTPUT ${CMAKE_CURRENT_BINARY_DIR}/generated.h
    CONTENT "${files}static const struct test_file test_files[] = {\n${table}};\n${run}" @ONLY)
endif()

idf_component_register(
  SRCS runner.c ${test_sources} ${agent}/test-support/platform/src/test_platform.c
  INCLUDE_DIRS ${agent}/test-support
  PRIV_INCLUDE_DIRS ${CMAKE_CURRENT_BINARY_DIR} ${core}/src ${core}/test
    ${agent}/test-support/platform/include ${agent}/ports/posix/include ${agent}/ports/esp-idf/iof/src
  PRIV_REQUIRES iof esp_psram
  LDFRAGMENTS linker.lf)

if(NOT CMAKE_BUILD_EARLY_EXPANSION)
  # Every file that includes iof/iof.h includes the flag header.
  idf_component_get_property(iof_lib iof COMPONENT_LIB)
  target_include_directories(${iof_lib} PUBLIC ${agent}/test-support)
  set_source_files_properties(${core}/test/${IOF_CORE_TEST}_test.c PROPERTIES
    COMPILE_DEFINITIONS "main=iof_test_main;fopen=iof_test_fopen")
  # flag_set_support.h's helpers are not all used by every test. A truncated header line
  # of a vector fails its test, and only an optimising build, as this one is, warns of it.
  target_compile_options(${COMPONENT_LIB} PRIVATE -Wno-unused-function -Wno-format-truncation)
endif()
