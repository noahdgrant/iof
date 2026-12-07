/* The ESP-IDF layer's look at how the last boot ended, apart so the host test can stand
 * for a start. */
#ifndef IOF_ESP_IDF_LATCH_H
#define IOF_ESP_IDF_LATCH_H

/* Notes a crash in RAM until the agent has handled it. It runs by itself before app_main,
 * so a firmware that restarts or sleeps before it starts the agent loses no crash. */
void iof_esp_idf_latch_crash(void);

#endif
