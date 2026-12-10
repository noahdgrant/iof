# The sample's signature check takes SHA-256 and p256-m from Mbed TLS, pinned once: the
# firmware and the host test both include this file. Sets iof_p256_sources and
# iof_p256_includes, and iof_p256_config, the definition that names the sample's config.
# SOURCE_SUBDIR names a folder that does not exist, so this only downloads it.
include(${CMAKE_CURRENT_LIST_DIR}/../../../agent/download.cmake)
iof_fetch_declare(mbedtls
  URL https://github.com/Mbed-TLS/mbedtls/releases/download/mbedtls-3.6.4/mbedtls-3.6.4.tar.bz2
  URL_HASH SHA256=ec35b18a6c593cf98c3e30db8b98ff93e8940a8c4e690e66b41dfc011d678110
  SOURCE_SUBDIR none DOWNLOAD_EXTRACT_TIMESTAMP TRUE)
FetchContent_MakeAvailable(mbedtls)
set(iof_p256_sources
  ${mbedtls_SOURCE_DIR}/library/sha256.c ${mbedtls_SOURCE_DIR}/library/platform_util.c
  ${mbedtls_SOURCE_DIR}/3rdparty/p256-m/p256-m/p256-m.c)
set(iof_p256_includes
  ${CMAKE_CURRENT_LIST_DIR}/src ${mbedtls_SOURCE_DIR}/include
  ${mbedtls_SOURCE_DIR}/3rdparty/p256-m/p256-m)
set(iof_p256_config "MBEDTLS_CONFIG_FILE=\"sample_mbedtls_config.h\"")
