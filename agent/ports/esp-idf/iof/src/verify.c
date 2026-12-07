#include "verify.h"

#include "mbedtls/bignum.h"
#include "mbedtls/ecdsa.h"
#include "mbedtls/ecp.h"
#include "mbedtls/sha256.h"

int iof_esp_idf_verify_p256(void *ctx, const uint8_t *key, const struct iof_part *parts,
                            size_t count, const uint8_t *signature)
{
    mbedtls_ecp_group group;
    mbedtls_ecp_point point;
    mbedtls_mpi r, s;
    mbedtls_sha256_context sha;
    unsigned char hash[32];
    int rc;

    (void)ctx;
    mbedtls_ecp_group_init(&group);
    mbedtls_ecp_point_init(&point);
    mbedtls_mpi_init(&r);
    mbedtls_mpi_init(&s);
    mbedtls_sha256_init(&sha);

    rc = mbedtls_ecp_group_load(&group, MBEDTLS_ECP_DP_SECP256R1);
    /* The point's check that it lies on the curve is part of reading it. */
    if (rc == 0)
        rc = mbedtls_ecp_point_read_binary(&group, &point, key, 65);
    if (rc == 0)
        rc = mbedtls_mpi_read_binary(&r, signature, 32);
    if (rc == 0)
        rc = mbedtls_mpi_read_binary(&s, signature + 32, 32);
    if (rc == 0)
        rc = mbedtls_sha256_starts(&sha, 0);
    for (size_t i = 0; rc == 0 && i < count; i++)
        rc = mbedtls_sha256_update(&sha, parts[i].data, parts[i].len);
    if (rc == 0)
        rc = mbedtls_sha256_finish(&sha, hash);
    if (rc == 0)
        rc = mbedtls_ecdsa_verify(&group, hash, sizeof hash, &point, &r, &s);

    mbedtls_sha256_free(&sha);
    mbedtls_mpi_free(&s);
    mbedtls_mpi_free(&r);
    mbedtls_ecp_point_free(&point);
    mbedtls_ecp_group_free(&group);
    return rc == 0 ? 0 : -1;
}
