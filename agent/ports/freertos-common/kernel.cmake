# The FreeRTOS kernel, pinned once: the build on Linux for the tests and each firmware
# for a chip include this. The kernel's own CMake build wants a configuration target, and these
# builds name the sources themselves, so SOURCE_SUBDIR (a folder with no CMakeLists.txt)
# makes this only a download.
include(${CMAKE_CURRENT_LIST_DIR}/../../download.cmake)
iof_fetch_declare(freertos_kernel
  URL https://github.com/FreeRTOS/FreeRTOS-Kernel/archive/refs/tags/V11.3.0.tar.gz
  URL_HASH SHA256=76530a6bab55233e34e07c8df59f0d4c2e06db473763f8d33277d4fa10950084
  SOURCE_SUBDIR none
  DOWNLOAD_EXTRACT_TIMESTAMP TRUE)
