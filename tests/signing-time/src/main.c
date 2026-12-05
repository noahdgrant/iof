/* Times ECDSA P-256 verification and SHA-256 with PSA Crypto on the board (IOF-51,
 * IOF-52). It makes a P-256 key, signs a SHA-256 hash with it, and times RUNS
 * verifications, and RUNS hashes of each size from 256 bytes to 1 KB, with Zephyr's
 * timing functions. Every line it prints starts "sigtime:"; the last is "sigtime: done",
 * or one that says what failed. */
#include <psa/crypto.h>
#include <zephyr/kernel.h>
#include <zephyr/sys/printk.h>
#include <zephyr/timing/timing.h>

#define RUNS 10

int main(void)
{
	static uint8_t set[1024];
	uint8_t hash[32], sig[64];
	size_t len;
	psa_key_id_t key;
	psa_key_attributes_t a = PSA_KEY_ATTRIBUTES_INIT;

	printk("sigtime: cpu %u Hz\n", (unsigned)sys_clock_hw_cycles_per_sec());
	if (psa_crypto_init() != PSA_SUCCESS) {
		printk("sigtime: init failed\n");
		return 0;
	}
	psa_set_key_type(&a, PSA_KEY_TYPE_ECC_KEY_PAIR(PSA_ECC_FAMILY_SECP_R1));
	psa_set_key_bits(&a, 256);
	psa_set_key_usage_flags(&a, PSA_KEY_USAGE_SIGN_HASH | PSA_KEY_USAGE_VERIFY_HASH);
	psa_set_key_algorithm(&a, PSA_ALG_ECDSA(PSA_ALG_SHA_256));
	if (psa_generate_key(&a, &key) != PSA_SUCCESS) {
		printk("sigtime: keygen failed\n");
		return 0;
	}
	for (size_t i = 0; i < sizeof(set); i++) {
		set[i] = (uint8_t)i;
	}

	timing_init();
	timing_start();
	for (size_t n = 256; n <= sizeof(set); n *= 2) {
		timing_t t0 = timing_counter_get();

		for (int r = 0; r < RUNS; r++) {
			psa_status_t s = psa_hash_compute(PSA_ALG_SHA_256, set, n, hash,
							  sizeof(hash), &len);

			if (s != PSA_SUCCESS) {
				printk("sigtime: sha256 failed %d\n", s);
				return 0;
			}
		}
		timing_t t1 = timing_counter_get();
		uint64_t ns = timing_cycles_to_ns(timing_cycles_get(&t0, &t1)) / RUNS;

		printk("sigtime: sha256 %u bytes: %u us\n", (unsigned)n, (unsigned)(ns / 1000));
	}
	if (psa_sign_hash(key, PSA_ALG_ECDSA(PSA_ALG_SHA_256), hash, sizeof(hash), sig,
			  sizeof(sig), &len) != PSA_SUCCESS) {
		printk("sigtime: sign failed\n");
		return 0;
	}
	uint64_t min = UINT64_MAX, max = 0, sum = 0;

	for (int r = 0; r < RUNS; r++) {
		timing_t t0 = timing_counter_get();
		psa_status_t s = psa_verify_hash(key, PSA_ALG_ECDSA(PSA_ALG_SHA_256), hash,
						 sizeof(hash), sig, len);
		timing_t t1 = timing_counter_get();
		uint64_t ns = timing_cycles_to_ns(timing_cycles_get(&t0, &t1));

		if (s != PSA_SUCCESS) {
			printk("sigtime: verify failed %d\n", s);
			return 0;
		}
		sum += ns;
		min = MIN(min, ns);
		max = MAX(max, ns);
	}
	printk("sigtime: ecdsa p256 verify x%d: min %u ms, mean %u ms, max %u ms\n", RUNS,
	       (unsigned)(min / 1000000), (unsigned)(sum / RUNS / 1000000),
	       (unsigned)(max / 1000000));
	printk("sigtime: done\n");
	return 0;
}
