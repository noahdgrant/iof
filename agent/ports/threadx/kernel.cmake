# Eclipse ThreadX, pinned once: the Linux test build and the STM32L476 example both
# include this. ThreadX's own CMake build adds debug settings for its ports and its
# samples, and these builds name the sources themselves, so SOURCE_SUBDIR (a folder with
# no CMakeLists.txt) makes this only a download.
include(${CMAKE_CURRENT_LIST_DIR}/../../download.cmake)
iof_fetch_declare(threadx
  URL https://github.com/eclipse-threadx/threadx/archive/refs/tags/v6.5.2.202603b_rel.tar.gz
  URL_HASH SHA256=a85e03dc0b3382cc7c261f8b9697fc4fc48dca7cf39597dae059bc634813c00f
  SOURCE_SUBDIR none
  DOWNLOAD_EXTRACT_TIMESTAMP TRUE)
