# SHA-256 and the P-256 signature check (p256-m) from Mbed TLS, pinned, for the chip
# struct's verify_p256, which ST's HAL has no call for. Mbed TLS is Apache-2.0 here.
# Defines the library iof_sample_verify, from src/verify.c. Only a download: Mbed TLS's
# own build is not used, so SOURCE_SUBDIR names a folder that does not exist.
include(${CMAKE_CURRENT_LIST_DIR}/../../../agent/download.cmake)
iof_fetch_declare(mbedtls
  URL https://github.com/Mbed-TLS/mbedtls/releases/download/mbedtls-3.6.8/mbedtls-3.6.8.tar.bz2
  URL_HASH SHA256=bc54b818e87f49c0b3281dd85d24adaede0e63b4e822e3fbd49c005a38b9595b
  SOURCE_SUBDIR none DOWNLOAD_EXTRACT_TIMESTAMP TRUE)
FetchContent_MakeAvailable(mbedtls)

add_library(iof_sample_verify STATIC
  ${CMAKE_CURRENT_LIST_DIR}/src/verify.c
  ${mbedtls_SOURCE_DIR}/library/sha256.c
  ${mbedtls_SOURCE_DIR}/library/platform_util.c
  ${mbedtls_SOURCE_DIR}/3rdparty/p256-m/p256-m/p256-m.c)
target_include_directories(iof_sample_verify
  PUBLIC ${CMAKE_CURRENT_LIST_DIR}/src
  PRIVATE ${mbedtls_SOURCE_DIR}/include ${mbedtls_SOURCE_DIR}/library
          ${mbedtls_SOURCE_DIR}/3rdparty/p256-m/p256-m
          ${CMAKE_CURRENT_LIST_DIR}/../../../agent/core/include)
target_compile_definitions(iof_sample_verify PRIVATE "MBEDTLS_CONFIG_FILE=\"sample_mbedtls_config.h\"")
# Only the check is used: the linker drops p256-m's signing and key making.
target_compile_options(iof_sample_verify PRIVATE -ffunction-sections -fdata-sections)
