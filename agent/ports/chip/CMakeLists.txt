# The chip layer (design: platforms v1): the struct a firmware developer fills in for a
# chip, joined with an operating system's lock and clock into the core's platform.
add_library(iof_chip src/chip.c)
target_include_directories(iof_chip PUBLIC include)
target_link_libraries(iof_chip PUBLIC iof_core)

add_executable(chip_test test/chip_test.c)
target_link_libraries(chip_test PRIVATE iof_chip iof_test_support)
add_test(NAME chip COMMAND chip_test)
