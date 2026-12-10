# Declaring the firmware's flags as files (design/agent.md; IOF-4, IOF-85, IOF-131).
#
# Each flag is one file in a folder. The file's name is the flag's name and its extension
# is the kind: `new-filter.live` is a live flag called "new-filter", `new-modem.restart`
# a restart flag. The file may be empty or say in a comment what the flag is for. It may
# also state the condition on which the agent confirms the flag itself
# (design/agent.md, Confirming by condition), as either or both of the lines
#
#   confirm-after-seconds 86400
#   confirm-after-boots 3
#
# Every other line is blank or starts with `#`.
#
#   iof_declare_flags(<target> <folder>)
#
# writes the flag header into the target's build folder, adds it to the target's include
# path and names it to the build as IOF_FLAGS_HEADER. The header lists the flags sorted by
# name, in byte order, and expands IOF_DEFINE_FLAGS (iof/flags.h), so a flag's C name is
# its name in upper case with each character a C name can't hold turned into `_`:
# `new-filter` is IOF_FLAG_NEW_FILTER.
#
#   iof_flags_generate(<folder> <header>)
#
# only writes the header; run alone with
# `cmake -DIOF_FLAGS_FOLDER=<folder> -DIOF_FLAGS_HEADER_OUT=<header> -P iof_flags.cmake`.
#
# A condition goes into the header as IOF_FLAG_CONFIRMS(X), one X(C_NAME, seconds, boots)
# for each flag that states one, 0 for what it does not state.
#
# The build fails, naming the files, when a line is not a comment or one of those two,
# when a name is not a valid flag name (a letter, then
# letters, digits, `.`, `_` and `-`), when an extension is not a kind, when two flags make
# the same C name or have the same identifier, and when the folder holds no flag. A flag's
# identifier, which a flag set carries in place of its name, is the 32-bit FNV-1a hash of
# the name (design/protocol/decisions/2026-12-09-flag-identifiers.md).

# The identifier of the flag `name`.
function(iof_flag_hash name out)
  string(HEX "${name}" hex)
  string(LENGTH "${hex}" length)
  set(hash 2166136261)
  set(at 0)
  while(at LESS length)
    string(SUBSTRING "${hex}" ${at} 2 byte)
    math(EXPR hash "((${hash} ^ 0x${byte}) * 16777619) & 0xffffffff")
    math(EXPR at "${at} + 2")
  endwhile()
  set(${out} ${hash} PARENT_SCOPE)
endfunction()

# The condition the flag file `path` states: seconds and boots, 0 for each it does not,
# and a line of `problems` for each line it can't take.
function(iof_flag_condition path entry out_seconds out_boots problems_var)
  set(seconds 0)
  set(boots 0)
  set(problems "${${problems_var}}")
  file(READ "${path}" text)
  # A ';' or a bracket in a comment must not split or join CMake's list of lines.
  string(REGEX REPLACE "[][;]" "." text "${text}")
  string(REGEX REPLACE "\r?\n" ";" lines "${text}")
  foreach(line IN LISTS lines)
    string(STRIP "${line}" line)
    if(line STREQUAL "" OR line MATCHES "^#")
      continue()
    endif()
    if(NOT line MATCHES "^confirm-after-(seconds|boots)[ \t]+([1-9][0-9]*)$")
      string(APPEND problems "\n  ${entry}: '${line}' is not 'confirm-after-seconds <n>', 'confirm-after-boots <n>' with n above 0, or a # comment")
      continue()
    endif()
    set(what "${CMAKE_MATCH_1}")
    set(count "${CMAKE_MATCH_2}")
    string(LENGTH "${count}" digits)
    if(digits GREATER 10 OR count GREATER 4294967295)
      string(APPEND problems "\n  ${entry}: confirm-after-${what} is more than 4294967295")
    elseif(NOT ${what} EQUAL 0)
      string(APPEND problems "\n  ${entry}: confirm-after-${what} is stated twice")
    else()
      set(${what} ${count})
    endif()
  endforeach()
  set(${out_seconds} ${seconds} PARENT_SCOPE)
  set(${out_boots} ${boots} PARENT_SCOPE)
  set(${problems_var} "${problems}" PARENT_SCOPE)
endfunction()

function(iof_flags_generate folder header)
  if(NOT IS_DIRECTORY "${folder}")
    message(FATAL_ERROR "IoF flags: '${folder}' is not a folder of flag files")
  endif()
  set(depends)
  if(NOT CMAKE_SCRIPT_MODE_FILE)
    set(depends CONFIGURE_DEPENDS)
  endif()
  file(GLOB entries RELATIVE "${folder}" ${depends} "${folder}/*")
  list(SORT entries)

  set(problems)
  set(names)
  foreach(entry IN LISTS entries)
    if(entry MATCHES "^(.*)\\.([^.]*)$")
      set(name "${CMAKE_MATCH_1}")
      set(kind "${CMAKE_MATCH_2}")
    else()
      set(name "${entry}")
      set(kind "")
    endif()
    set(ok TRUE)
    if(NOT name MATCHES "^[A-Za-z][A-Za-z0-9._-]*$")
      string(APPEND problems "\n  ${entry}: '${name}' is not a valid flag name: use a letter, then letters, digits, '.', '_' and '-'")
      set(ok FALSE)
    endif()
    if(NOT kind STREQUAL "live" AND NOT kind STREQUAL "restart")
      string(APPEND problems "\n  ${entry}: '${kind}' is not a kind: end the name with .live or .restart")
      set(ok FALSE)
    endif()
    if(ok)
      string(TOUPPER "${name}" id)
      string(REGEX REPLACE "[^A-Z0-9_]" "_" id "${id}")
      iof_flag_hash("${name}" hash)
      if(DEFINED IOF_FLAG_FILE_${id})
        string(APPEND problems "\n  ${IOF_FLAG_FILE_${id}} and ${entry} both make IOF_FLAG_${id}")
      elseif(DEFINED IOF_FLAG_HASHED_${hash})
        math(EXPR hex "${hash}" OUTPUT_FORMAT HEXADECIMAL)
        string(APPEND problems "\n  ${IOF_FLAG_HASHED_${hash}_FILE} and ${entry}: the flags '${IOF_FLAG_HASHED_${hash}}' and '${name}' have one identifier, ${hex}: rename one")
      else()
        set(IOF_FLAG_HASHED_${hash} "${name}")
        set(IOF_FLAG_HASHED_${hash}_FILE "${entry}")
        set(IOF_FLAG_FILE_${id} "${entry}")
        list(APPEND names "${name}")
        set(IOF_FLAG_KIND_${name} "${kind}")
        set(IOF_FLAG_ID_${name} "${id}")
        if(NOT IS_DIRECTORY "${folder}/${entry}")
          iof_flag_condition("${folder}/${entry}" "${entry}"
            IOF_FLAG_SECONDS_${name} IOF_FLAG_BOOTS_${name} problems)
          if(depends)
            # The glob sees a file come or go; this sees its condition change.
            set_property(DIRECTORY APPEND PROPERTY CMAKE_CONFIGURE_DEPENDS "${folder}/${entry}")
          endif()
        endif()
      endif()
    endif()
  endforeach()
  if(NOT entries)
    string(APPEND problems "\n  the folder holds no flag file")
  endif()
  if(problems)
    message(FATAL_ERROR "IoF flags in ${folder}:${problems}")
  endif()

  list(SORT names)
  set(text "/* Written by the build from the flag files. Do not edit. */\n#include \"iof/flags.h\"\n\n#define IOF_GENERATED_FLAGS(X)")
  foreach(name IN LISTS names)
    if(IOF_FLAG_KIND_${name} STREQUAL "live")
      set(kind IOF_LIVE)
    else()
      set(kind IOF_RESTART)
    endif()
    string(APPEND text " \\\n    X(${IOF_FLAG_ID_${name}}, \"${name}\", ${kind})")
  endforeach()
  set(conditions)
  foreach(name IN LISTS names)
    if(IOF_FLAG_SECONDS_${name} OR IOF_FLAG_BOOTS_${name})
      string(APPEND conditions " \\\n    X(${IOF_FLAG_ID_${name}}, ${IOF_FLAG_SECONDS_${name}}u, ${IOF_FLAG_BOOTS_${name}}u)")
    endif()
  endforeach()
  if(conditions)
    string(APPEND text "\n\n#define IOF_FLAG_CONFIRMS(X)${conditions}")
  endif()
  string(APPEND text "\n\nIOF_DEFINE_FLAGS(IOF_GENERATED_FLAGS)\n")

  # Leave the file alone when nothing changed, so that the build does not start over.
  set(current "")
  if(EXISTS "${header}")
    file(READ "${header}" current)
  endif()
  if(NOT current STREQUAL text)
    file(WRITE "${header}" "${text}")
  endif()
endfunction()

# The header of <target>, written where only that target sees it.
function(iof_flags_header_dir target out)
  set(${out} "${CMAKE_CURRENT_BINARY_DIR}/iof_flags/${target}" PARENT_SCOPE)
endfunction()

function(iof_declare_flags target folder)
  iof_flags_header_dir(${target} dir)
  iof_flags_generate("${folder}" "${dir}/iof_flags.h")
  target_include_directories(${target} PUBLIC "${dir}")
  target_compile_definitions(${target} PUBLIC "IOF_FLAGS_HEADER=\"iof_flags.h\"")
endfunction()

if(CMAKE_SCRIPT_MODE_FILE STREQUAL CMAKE_CURRENT_LIST_FILE)
  if(NOT IOF_FLAGS_FOLDER OR NOT IOF_FLAGS_HEADER_OUT)
    message(FATAL_ERROR "Give -DIOF_FLAGS_FOLDER and -DIOF_FLAGS_HEADER_OUT")
  endif()
  iof_flags_generate("${IOF_FLAGS_FOLDER}" "${IOF_FLAGS_HEADER_OUT}")
endif()
