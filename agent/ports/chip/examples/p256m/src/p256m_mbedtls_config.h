/* All of Mbed TLS this firmware builds: SHA-256 and the p256-m P-256 code. Not named
 * mbedtls_config.h, which Mbed TLS would find its own of first. */
#define MBEDTLS_SHA256_C
#define MBEDTLS_PSA_P256M_DRIVER_ENABLED
