# The IoF agent's tests on NuttX (design: posix v1.2), built into NuttX as builtin
# programs. Link this directory into apps/external of a NuttX apps tree;
# scripts/test-nuttx.sh does that and runs the programs on the simulator, and
# scripts/test-board-nuttx.sh builds the board test for the STM32L476 Discovery kit.
if(CONFIG_IOF_TESTS OR CONFIG_IOF_BOARD_TEST)
  include(${CMAKE_CURRENT_LIST_DIR}/sources.cmake)
  # The test firmware's settings are the Linux test build's, which agent/CMakeLists.txt
  # sets once: they come from there, not from a copy.
  file(STRINGS ${IOF_AGENT_DIR}/CMakeLists.txt settings
       REGEX "^set\\(IOF_TEST_(CONTACT|STORAGE) ")
  set(IOF_NUTTX_TEST_DEFINITIONS IOF_POSIX_MBEDTLS "IOF_FLAGS_HEADER=\"test_flags.h\"")
  foreach(line ${settings})
    string(REGEX REPLACE "^set\\(IOF_TEST_[A-Z]+ (.*)\\)$" "\\1" values "${line}")
    separate_arguments(values)
    list(APPEND IOF_NUTTX_TEST_DEFINITIONS ${values})
  endforeach()
  # NuttX links every program into one image, so the agent is one library the programs
  # share, and the programs' hooks for the firmware are defined once.
  nuttx_add_library(iof_agent)
  target_sources(iof_agent PRIVATE ${IOF_NUTTX_SOURCES})
  target_include_directories(iof_agent PRIVATE ${IOF_NUTTX_INCLUDES}
    ${IOF_AGENT_DIR}/core/test/firmware)
  target_compile_definitions(iof_agent PRIVATE ${IOF_NUTTX_TEST_DEFINITIONS})
  target_link_libraries(iof_agent PUBLIC mbedtls)
  nuttx_add_library(iof_test_hooks)
  target_sources(iof_test_hooks PRIVATE ${IOF_AGENT_DIR}/ports/posix/test/app_hooks.c)
  target_include_directories(iof_test_hooks PRIVATE ${IOF_NUTTX_INCLUDES}
    ${IOF_AGENT_DIR}/core/test/firmware)
  target_compile_definitions(iof_test_hooks PRIVATE ${IOF_NUTTX_TEST_DEFINITIONS})
  if(CONFIG_IOF_BOARD_TEST)
    # The board test: the crash and power-cut cases on the kit, with the firmware's own
    # board glue, which NuttX 13.1.1 lacks (stm32l476vg-disco/board.c).
    nuttx_add_application(
      NAME iof_board_test
      STACKSIZE 16384
      SRCS stm32l476vg-disco/board_test.c stm32l476vg-disco/board.c
      INCLUDE_DIRECTORIES ${IOF_NUTTX_INCLUDES} ${IOF_AGENT_DIR}/core/test
                          ${IOF_AGENT_DIR}/core/test/firmware
                          ${CMAKE_CURRENT_LIST_DIR}/stm32l476vg-disco
      DEFINITIONS ${IOF_NUTTX_TEST_DEFINITIONS} IOF_TEST_HOOKS_ELSEWHERE
      DEPENDS iof_agent iof_test_hooks)
  endif()
endif()
if(CONFIG_IOF_TESTS)
  nuttx_add_application(
    NAME iof_nuttx_tests
    STACKSIZE 16384
    SRCS ${IOF_AGENT_DIR}/ports/posix/test/nuttx_runner.c)
  foreach(test restart mqtt verify)
    nuttx_add_application(
      NAME iof_${test}_test
      STACKSIZE 16384
      SRCS ${IOF_AGENT_DIR}/ports/posix/test/${test}_test.c
      INCLUDE_DIRECTORIES ${IOF_NUTTX_INCLUDES} ${IOF_AGENT_DIR}/core/test
                          ${IOF_AGENT_DIR}/core/test/firmware
      DEFINITIONS ${IOF_NUTTX_TEST_DEFINITIONS} IOF_TEST_HOOKS_ELSEWHERE
      DEPENDS iof_agent iof_test_hooks)
  endforeach()
endif()
