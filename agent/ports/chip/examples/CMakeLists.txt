# The tests of the examples a firmware developer fills the chip struct in with, which need
# no board: the STM32L476's record store, on a RAM flash, with its recovery after a failed
# write or a cut in power, and the signature check in software.
add_executable(store_test stm32l476/test/store_test.c stm32l476/src/store_log.c)
target_include_directories(store_test PRIVATE stm32l476/src)
target_link_libraries(store_test PRIVATE iof_core iof_test_support)
add_test(NAME stm32l476_store COMMAND store_test)

include(p256m/p256m.cmake)
add_executable(p256m_verify_test p256m/test/p256m_verify_test.c)
target_link_libraries(p256m_verify_test PRIVATE p256m_verify iof_test_support -Wl,--gc-sections)
add_test(NAME p256m_verify COMMAND p256m_verify_test)
