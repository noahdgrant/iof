# The NuttX reset cause, against a stub of NuttX's boardctl header: the port builds it
# from NuttX's own header on NuttX, where scripts/test-nuttx.sh uses it. The other tests of
# this folder run only on NuttX (../CMakeLists.txt).
iof_builds_on(posix)
add_executable(nuttx_cause_test nuttx_cause_test.c ../src/nuttx.c)
target_include_directories(nuttx_cause_test PRIVATE ../include nuttx_stub)
target_link_libraries(nuttx_cause_test PRIVATE iof_posix iof_test_support)
add_test(NAME nuttx_cause COMMAND nuttx_cause_test)
