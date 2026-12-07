/* All of Mbed TLS the signature check uses (verify_p256.c). */
#define MBEDTLS_SHA256_C
/* Without it p256-m.c compiles to nothing. */
#define MBEDTLS_PSA_P256M_DRIVER_ENABLED
