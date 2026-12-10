# The agent core on the Linux port, with FLAGS live flags declared, and the program that
# measures its reports. Its storage sizes fit a set of every count run.sh measures.
cmake_minimum_required(VERSION 3.16)
project(set_size_report C)
set(FLAGS 1 CACHE STRING "Flags the firmware declares")

set(agent ${CMAKE_CURRENT_SOURCE_DIR}/../../../../agent)
include(${agent}/core/sources.cmake)
include(${agent}/zcbor.cmake)

# The flag list: new-behaviour-000000 and on, as the flag set program names them.
set(rows "")
math(EXPR last "${FLAGS} - 1")
foreach(i RANGE ${last})
  string(LENGTH "${i}" digits)
  math(EXPR pad "6 - ${digits}")
  string(REPEAT "0" ${pad} zeros)
  string(APPEND rows "    X(F${i}, \"new-behaviour-${zeros}${i}\", IOF_LIVE) \\\n")
endforeach()
file(WRITE ${CMAKE_CURRENT_BINARY_DIR}/size_flags.h
  "#include \"iof/flags.h\"\n#define SIZE_FLAGS(X) \\\n${rows}\nIOF_DEFINE_FLAGS(SIZE_FLAGS)\n")

find_package(OpenSSL 3 REQUIRED COMPONENTS Crypto)
add_executable(report main.c ${IOF_CORE_SOURCES} ${agent}/ports/linux/src/linux_port.c)
target_include_directories(report PRIVATE ${CMAKE_CURRENT_BINARY_DIR} ${agent}/core/include
  ${agent}/core/src ${agent}/ports/linux/include)
target_compile_definitions(report PRIVATE "IOF_FLAGS_HEADER=\"size_flags.h\""
  IOF_CONTACT_LIMIT_S=3600 IOF_CONTACT_SAVE_S=600
  IOF_SET_SLOT_SIZE=65536 IOF_SET_PIECE_SIZE=256 IOF_RECEIVE_BUFFER_SIZE=65536)
target_link_libraries(report PRIVATE zcbor OpenSSL::Crypto)
