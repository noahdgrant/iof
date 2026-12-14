/* The parts of esp-mqtt's mqtt_client.h the transport uses, with the same names. The
 * fake client is in esp_idf_mqtt_test.c; the build on ESP-IDF checks the transport
 * against the real header. */
#ifndef IOF_TEST_MQTT_CLIENT_H
#define IOF_TEST_MQTT_CLIENT_H

typedef struct esp_mqtt_client *esp_mqtt_client_handle_t;

typedef enum {
    MQTT_EVENT_CONNECTED,
    MQTT_EVENT_DISCONNECTED,
    MQTT_EVENT_SUBSCRIBED,
    MQTT_EVENT_PUBLISHED,
    MQTT_EVENT_DATA,
    MQTT_EVENT_DELETED,
    MQTT_EVENT_ERROR
} esp_mqtt_event_id_t;

typedef enum { MQTT_PROTOCOL_V_3_1_1 = 4, MQTT_PROTOCOL_V_5 = 5 } esp_mqtt_protocol_ver_t;

typedef struct {
    esp_mqtt_event_id_t event_id;
    esp_mqtt_client_handle_t client;
    char *data;
    int data_len;
    int total_data_len;
    int current_data_offset;
    char *topic;
    int topic_len;
    int msg_id;
    int session_present;
    esp_mqtt_protocol_ver_t protocol_ver;
} esp_mqtt_event_t;

typedef esp_mqtt_event_t *esp_mqtt_event_handle_t;

typedef struct {
    const char *filter;
    int qos;
} esp_mqtt_topic_t;

int esp_mqtt_client_publish(esp_mqtt_client_handle_t client, const char *topic,
                            const char *data, int len, int qos, int retain);
int esp_mqtt_client_subscribe_multiple(esp_mqtt_client_handle_t client,
                                       const esp_mqtt_topic_t *topic_list, int size);

#endif
