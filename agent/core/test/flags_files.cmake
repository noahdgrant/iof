# Tests iof_flags.cmake: the header it writes from a folder of flag files, and each
# refusal (design/agent.md). Run with cmake -P, given GENERATOR (iof_flags.cmake) and
# WORK (a scratch folder).

# generate(<case> <file>...): a folder of those empty files; sets output and failed.
function(generate case)
  set(folder ${WORK}/${case})
  file(REMOVE_RECURSE ${folder})
  file(MAKE_DIRECTORY ${folder})
  foreach(file IN LISTS ARGN)
    if(file MATCHES "/$")
      file(MAKE_DIRECTORY ${folder}/${file})
    else()
      file(WRITE ${folder}/${file} "")
    endif()
  endforeach()
  execute_process(
    COMMAND ${CMAKE_COMMAND} -DIOF_FLAGS_FOLDER=${folder}
      -DIOF_FLAGS_HEADER_OUT=${WORK}/${case}.h -P ${GENERATOR}
    RESULT_VARIABLE status ERROR_VARIABLE error)
  set(failed ${status} PARENT_SCOPE)
  set(output "${error}" PARENT_SCOPE)
  set(header ${WORK}/${case}.h PARENT_SCOPE)
endfunction()

include(${GENERATOR})
foreach(case "a;3826002220" "foobar;3214735720")
  list(GET case 0 name)
  list(GET case 1 expected)
  iof_flag_hash(${name} got)
  if(NOT got EQUAL expected)
    message(FATAL_ERROR "the identifier of ${name} is ${got}, not ${expected}")
  endif()
endforeach()

function(expect_header case expected)
  generate(${case} ${ARGN})
  if(NOT failed EQUAL 0)
    message(FATAL_ERROR "${case}: the generator failed: ${output}")
  endif()
  file(READ ${header} text)
  string(REGEX REPLACE "^/\\*[^\n]*\\*/\n" "" text "${text}")
  if(NOT text STREQUAL expected)
    message(FATAL_ERROR "${case}: wrote\n${text}\nexpected\n${expected}")
  endif()
endfunction()

function(expect_refusal case pattern)
  generate(${case} ${ARGN})
  if(failed EQUAL 0)
    message(FATAL_ERROR "${case}: the generator accepted the folder")
  endif()
  if(NOT output MATCHES "${pattern}")
    message(FATAL_ERROR "${case}: the refusal\n${output}\ndoes not match ${pattern}")
  endif()
endfunction()

# Sorted by flag name whatever the order of the files, kinds from the extensions, and a
# C name from each name (the dot of a name is its last dot's left side).
expect_header(sorted [[#include "iof/flags.h"

#define IOF_GENERATED_FLAGS(X) \
    X(A_B, "a.b", IOF_LIVE) \
    X(NEW_FILTER, "new-filter", IOF_LIVE) \
    X(NEW_MODEM, "new-modem", IOF_RESTART)

IOF_DEFINE_FLAGS(IOF_GENERATED_FLAGS)
]] new-modem.restart new-filter.live a.b.live)

# A flag file may state a condition to confirm on (IOF-292): seconds, boots or both.
function(expect_condition case content expected)
  set(folder ${WORK}/${case})
  file(REMOVE_RECURSE ${folder})
  file(WRITE ${folder}/a.live "${content}")
  execute_process(
    COMMAND ${CMAKE_COMMAND} -DIOF_FLAGS_FOLDER=${folder}
      -DIOF_FLAGS_HEADER_OUT=${WORK}/${case}.h -P ${GENERATOR}
    RESULT_VARIABLE status ERROR_VARIABLE error)
  if(NOT status EQUAL 0)
    message(FATAL_ERROR "${case}: the generator failed: ${error}")
  endif()
  file(READ ${WORK}/${case}.h text)
  if(expected STREQUAL "" AND text MATCHES "IOF_FLAG_CONFIRMS")
    message(FATAL_ERROR "${case}: wrote a condition:\n${text}")
  elseif(NOT expected STREQUAL "")
    string(FIND "${text}" "#define IOF_FLAG_CONFIRMS(X) \\\n    ${expected}\n" at)
    if(at EQUAL -1)
      message(FATAL_ERROR "${case}: wrote\n${text}\nwithout ${expected}")
    endif()
  endif()
endfunction()

expect_condition(seconds "# Soaks; a day [really]\nconfirm-after-seconds 86400\n" "X(A, 86400u, 0u)")
expect_condition(boots "confirm-after-boots 3" "X(A, 0u, 3u)")
expect_condition(both "\r\n  confirm-after-boots 3 \r\nconfirm-after-seconds\t60\r\n" "X(A, 60u, 3u)")
expect_condition(none "# confirm-after-boots 3\n\n" "")

function(expect_content_refusal case content pattern)
  set(folder ${WORK}/${case})
  file(REMOVE_RECURSE ${folder})
  file(WRITE ${folder}/a.live "${content}")
  execute_process(
    COMMAND ${CMAKE_COMMAND} -DIOF_FLAGS_FOLDER=${folder}
      -DIOF_FLAGS_HEADER_OUT=${WORK}/${case}.h -P ${GENERATOR}
    RESULT_VARIABLE status ERROR_VARIABLE error)
  if(status EQUAL 0 OR NOT error MATCHES "${pattern}")
    message(FATAL_ERROR "${case}: expected a refusal matching ${pattern}, got ${status}: ${error}")
  endif()
endfunction()

expect_content_refusal(mistyped "confirm_after_boots 3\n" "a\\.live: 'confirm_after_boots 3' is not")
expect_content_refusal(zero "confirm-after-boots 0\n" "a\\.live: 'confirm-after-boots 0' is not")
expect_content_refusal(not_a_number "confirm-after-seconds 1h\n" "a\\.live: 'confirm-after-seconds 1h' is not")
expect_content_refusal(too_large "confirm-after-seconds 4294967296\n" "more than 4294967295")
expect_content_refusal(twice "confirm-after-boots 1\nconfirm-after-boots 2\n" "stated twice")

expect_refusal(same_identifier "a-b\\.live and a_b\\.live both make IOF_FLAG_A_B"
  a-b.live a_b.live)
expect_refusal(same_name_two_kinds "a\\.live and a\\.restart both make IOF_FLAG_A"
  a.live a.restart)
expect_refusal(case_makes_same_identifier "Ab\\.live and ab\\.live both make IOF_FLAG_AB"
  Ab.live ab.live)
expect_refusal(starts_with_digit "9lives\\.live: '9lives' is not a valid flag name"
  9lives.live ok.live)
expect_refusal(empty_name "\\.live: '' is not a valid flag name" .live ok.live)
expect_refusal(bad_character "new filter\\.live: 'new filter' is not a valid flag name"
  "new filter.live")
expect_refusal(not_a_kind "notes\\.txt: 'txt' is not a kind" ok.live notes.txt)
expect_refusal(no_extension "readme: '' is not a kind" ok.live readme)
expect_refusal(folder_in_folder "sub\\.live: 'sub' is not a valid flag name|sub: '' is not a kind"
  ok.live sub/)
expect_refusal(no_flags "the folder holds no flag file")

# Two names with one identifier, their 32-bit FNV-1a hash (IOF-253), though their C names
# differ. The identifiers of "a" and "foobar" are the published values.
expect_refusal(same_hash
  "costarring\\.live and liquid\\.restart: the flags 'costarring' and 'liquid' have one identifier, 0x5e4daa9d: rename one"
  costarring.live liquid.restart ok.live)

# Every file at fault is named, not only the first.
generate(all_named 9a.live b.txt c-d.live c_d.live)
foreach(file 9a.live b.txt c_d.live)
  if(NOT output MATCHES "${file}")
    message(FATAL_ERROR "the refusal does not name ${file}: ${output}")
  endif()
endforeach()
