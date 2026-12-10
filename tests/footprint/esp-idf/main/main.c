/* The application scripts/footprint.sh esp-idf measures; see ../CMakeLists.txt. */
#include <stdio.h>

#include "nvs_flash.h"

#ifdef IOF_AGENT
#include "esp_timer.h"

#include "agent.h"
#include "iof/esp_idf.h"
#include "vector.h"

static void run_agent(void)
{
    static struct iof_chip chip;

    if (iof_esp_idf_chip(&chip) != 0 || iof_esp_idf_platform(&chip, &platform) != 0) {
        puts("footprint: the platform layer failed to start");
        return;
    }
    use_agent();
    printf("example-flag %s\n", iof_flag_is_on(IOF_FLAG_EXAMPLE) ? "on" : "off");
#ifdef IOF_TIME
    int64_t from = esp_timer_get_time();
    int rc = footprint_verify(chip.verify_p256, chip.ctx);
    int64_t to = esp_timer_get_time();
    if (rc != 0)
        puts("footprint verify failed");
    else
        printf("footprint verify_us=%ld\n", (long)(to - from));
#endif
}
#endif

void app_main(void)
{
    puts("footprint application");
    /* The application's own NVS partition, in both builds. */
    if (nvs_flash_init() != ESP_OK)
        puts("footprint: no NVS");
#ifdef IOF_AGENT
    run_agent();
#endif
}
