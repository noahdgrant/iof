# IoF for ESP-IDF

IoF (Internet of Flags) turns new firmware behaviour on and off on IoT devices. This component is the IoF agent for ESP-IDF 5.3 or later: it verifies a signed set of on/off flags, keeps it in NVS, and turns a flag on trial off again after a crash. With `CONFIG_IOF_MQTT` set, [`iof/esp_idf_mqtt.h`](https://github.com/noahdgrant/iof/blob/main/agent/ports/esp-idf/iof/include/iof/esp_idf_mqtt.h) carries them over your application's esp-mqtt client. With `CONFIG_IOF_BLE`, [`iof/esp_idf_ble.h`](https://github.com/noahdgrant/iof/blob/main/agent/ports/esp-idf/iof/include/iof/esp_idf_ble.h) is a BLE transport on NimBLE.

Add it to a project:

```
idf.py add-dependency noahdgrant/iof
```

Name `iof` in the `REQUIRES` or `PRIV_REQUIRES` of each component that uses the agent. To read a property of the component, as the step that adds your flag header does, name it `noahdgrant__iof`. [`include/iof/esp_idf.h`](https://github.com/noahdgrant/iof/blob/main/agent/ports/esp-idf/iof/include/iof/esp_idf.h) lists the rest of what a firmware does, and [`Kconfig`](https://github.com/noahdgrant/iof/blob/main/agent/ports/esp-idf/iof/Kconfig) the settings. None has a default, so a build fails until you set them.

The first build downloads [zcbor](https://github.com/NordicSemiconductor/zcbor), which the agent decodes with, from GitHub.

The server, the connectors and the rest of IoF are in the [repository](https://github.com/noahdgrant/iof).
