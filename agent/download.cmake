# Downloads for the CMake builds, tried again when they fail in a way that passes on its own.
# CMake's own URL download tries again only when it cannot connect, so one 504 from a
# server fails the build. Every FetchContent URL of the agent and its samples goes through
# here, so this file travels with agent/zcbor.cmake wherever that goes.
#
#   iof_fetch_declare(<name> URL <url> URL_HASH SHA256=<hash> [<FetchContent_Declare option>...])
#
# Downloads the archive into IOF_DOWNLOAD_DIR (the environment's, or else
# ${FETCHCONTENT_BASE_DIR}/downloads), named by its hash, then declares <name> with
# FetchContent_Declare from that file, URL_HASH and the other options unchanged. An archive
# already there with the hash is used with no request. Nothing is downloaded when
# FETCHCONTENT_SOURCE_DIR_<NAME> names the sources or FETCHCONTENT_FULLY_DISCONNECTED is on:
# FetchContent then does as it always does.
#
#   iof_download(<url> <sha256> <file>)
#
# The download alone. A failure that can pass (no connection, a timeout, a dropped or
# reset connection, or HTTP 408, 429 or 5xx) is tried again, IOF_RETRY_TRIES times in all
# (4), waiting IOF_RETRY_WAIT seconds before the second (5) and twice as long before each
# after, as scripts/retry.sh does; each failure is said. Any other failure, a 404 or a wrong
# hash among them, stops the build at once, and nothing is left at <file>. It is plain
# CMake, so it works wherever the agent builds, ESP-IDF's and NuttX's builds included.
include_guard(GLOBAL)
if(NOT CMAKE_SCRIPT_MODE_FILE)
  include(FetchContent)
endif()

function(iof_download url sha256 file)
  # curl's codes for a failure that can pass: a name not resolved for now (6), no
  # connection (7), a cut transfer (18), a timeout or a silent server (28), a TLS connect
  # that failed (35), no reply (52), a failed send or receive (55, 56) and a broken HTTP/2
  # stream (16, 92). Code 22 is an HTTP error, which passes only for the statuses below.
  set(passing_codes 6 7 16 18 28 35 52 55 56 92)
  string(TOLOWER "${sha256}" sha256)
  if(EXISTS "${file}")
    file(SHA256 "${file}" have)
    if(have STREQUAL sha256)
      return()
    endif()
  endif()
  set(tries 4)
  if(DEFINED ENV{IOF_RETRY_TRIES})
    set(tries $ENV{IOF_RETRY_TRIES})
  endif()
  set(wait 5)
  if(DEFINED ENV{IOF_RETRY_WAIT})
    set(wait $ENV{IOF_RETRY_WAIT})
  endif()
  get_filename_component(dir "${file}" DIRECTORY)
  file(MAKE_DIRECTORY "${dir}")
  set(partial "${file}.part")
  foreach(try RANGE 1 ${tries})
    file(REMOVE "${partial}")
    file(DOWNLOAD "${url}" "${partial}" STATUS status LOG log TLS_VERIFY ON INACTIVITY_TIMEOUT 60)
    list(GET status 0 code)
    list(GET status 1 said)
    if(code EQUAL 0)
      file(SHA256 "${partial}" got)
      if(NOT got STREQUAL sha256)
        file(REMOVE "${partial}")
        message(FATAL_ERROR "iof_download: ${url} has SHA-256 ${got}, not the pinned ${sha256}")
      endif()
      file(RENAME "${partial}" "${file}")
      return()
    endif()
    file(REMOVE "${partial}")
    # The last status line of the log is the answer's, after any redirect.
    set(http "")
    string(REGEX MATCHALL "HTTP/[0-9.]+ [0-9][0-9][0-9]" lines "${log}")
    if(lines)
      list(GET lines -1 last)
      string(REGEX REPLACE ".* " "" http "${last}")
    endif()
    set(passes FALSE)
    list(FIND passing_codes "${code}" known)
    if(known GREATER -1)
      set(passes TRUE)
    elseif(code EQUAL 22 AND http MATCHES "^(408|429|5[0-9][0-9])$")
      set(passes TRUE)
    endif()
    set(failure "${url}: ${said} (curl ${code})")
    if(http)
      set(failure "${url}: ${said} (curl ${code}, HTTP ${http})")
    endif()
    if(NOT passes)
      message(FATAL_ERROR "iof_download: ${failure}")
    endif()
    if(try EQUAL tries)
      message(FATAL_ERROR "iof_download: gave up after ${tries} tries: ${failure}")
    endif()
    message(WARNING "iof_download: try ${try} of ${tries} failed: ${failure}; trying again in ${wait}s")
    execute_process(COMMAND "${CMAKE_COMMAND}" -E sleep "${wait}")
    math(EXPR wait "${wait} * 2")
  endforeach()
endfunction()

function(iof_fetch_declare name)
  cmake_parse_arguments(PARSE_ARGV 1 arg "" "URL;URL_HASH" "")
  if(NOT arg_URL OR NOT arg_URL_HASH MATCHES "^SHA256=([0-9A-Fa-f]+)$")
    message(FATAL_ERROR "iof_fetch_declare(${name}): give one URL and URL_HASH SHA256=<hash>")
  endif()
  set(sha256 "${CMAKE_MATCH_1}")
  string(TOUPPER "${name}" upper)
  set(url "${arg_URL}")
  if(NOT FETCHCONTENT_SOURCE_DIR_${upper} AND NOT FETCHCONTENT_FULLY_DISCONNECTED)
    if(DEFINED ENV{IOF_DOWNLOAD_DIR})
      set(dir "$ENV{IOF_DOWNLOAD_DIR}")
    else()
      set(dir "${FETCHCONTENT_BASE_DIR}/downloads")
    endif()
    # The archive keeps its name's ending, from which FetchContent knows how to unpack it.
    get_filename_component(archive "${arg_URL}" NAME)
    string(TOLOWER "${sha256}" sha256)
    set(url "${dir}/${sha256}-${archive}")
    iof_download("${arg_URL}" "${sha256}" "${url}")
  endif()
  set(options ${arg_UNPARSED_ARGUMENTS})
  # CMake knows DOWNLOAD_EXTRACT_TIMESTAMP from 3.24, and before it reads the word as part
  # of URL_HASH, which then fails. Before 3.24 it keeps an archive's own times, as TRUE asks,
  # so the option is dropped there.
  list(FIND options DOWNLOAD_EXTRACT_TIMESTAMP at)
  if(CMAKE_VERSION VERSION_LESS 3.24 AND at GREATER -1)
    math(EXPR value_at "${at} + 1")
    list(GET options ${value_at} value)
    if(value)
      list(REMOVE_AT options ${at} ${value_at})
    endif()
  endif()
  FetchContent_Declare(${name} URL "${url}" URL_HASH "${arg_URL_HASH}" ${options})
endfunction()
