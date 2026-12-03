# Builds the store with two receive buffer sizes and checks that its RAM grows by
# exactly the difference (IOF-52). Run with cmake -P, given CC, SIZE (the size tool),
# SRC (store.c), INCLUDES (a ;-list), OUT (a folder) and FLAGS (a ;-list of -D options).
foreach(buffer 512 1536)
  execute_process(
    COMMAND ${CC} -std=c99 -c ${SRC} -o ${OUT}/store_${buffer}.o ${INCLUDES} ${FLAGS}
            -DIOF_RECEIVE_BUFFER_SIZE=${buffer}
    RESULT_VARIABLE built)
  if(NOT built EQUAL 0)
    message(FATAL_ERROR "store.c did not build with a ${buffer}-byte receive buffer")
  endif()
  execute_process(COMMAND ${SIZE} -A ${OUT}/store_${buffer}.o OUTPUT_VARIABLE sections)
  string(REGEX MATCH "\n\\.bss +([0-9]+)" found "${sections}")
  set(bss_${buffer} ${CMAKE_MATCH_1})
endforeach()
math(EXPR grew "${bss_1536} - ${bss_512}")
if(NOT grew EQUAL 1024)
  message(FATAL_ERROR "RAM grew by ${grew} bytes for a 1024-byte larger receive buffer")
endif()
message(STATUS "RAM grew by 1024 bytes for a 1024-byte larger receive buffer")
