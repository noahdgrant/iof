# libFuzzer targets for the parsers that read bytes from the network (design: agent v1,
# Testing). agent/CMakeLists.txt builds them, and the core under the sanitizers, when
# IOF_FUZZ is on; scripts/fuzz.sh runs them.
# Only the fuzz build, with clang, has these.
if(NOT IOF_FUZZ)
  return()
endif()

foreach(target envelope payload)
  string(TOUPPER ${target} upper)
  add_executable(fuzz_${target} flag_set_fuzz.c)
  target_compile_definitions(fuzz_${target} PRIVATE FUZZ_${upper})
  target_include_directories(fuzz_${target} PRIVATE ../core/src)
  # The envelope target leaves flag_set_support.h's cose_wrap unused.
  target_compile_options(fuzz_${target} PRIVATE -fsanitize=fuzzer -Wno-unused-function)
  target_link_options(fuzz_${target} PRIVATE -fsanitize=fuzzer)
  target_link_libraries(fuzz_${target} PRIVATE iof_core iof_test_support)
endforeach()
