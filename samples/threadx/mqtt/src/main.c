/* A ThreadX firmware that checks in with IoF over MQTT, and prints a line while the flag
 * status-led is on, as a device would light an LED. It runs on ThreadX's Linux port, as a
 * program on Linux (README.md). It uses the ThreadX port, its MQTT transport
 * (iof/threadx_mqtt.h) and coreMQTT, with a socket as coreMQTT's network.
 *
 * The parts that stay on a device are the transport's calls: publish_check_in,
 * on_mqtt_event and the loop of app_thread.
 *
 * It checks in when the agent says a report is ready, and every few seconds to collect a
 * change, and confirms the flag once it has shown it on. */
#include <errno.h>
#include <fcntl.h>
#include <netdb.h>
#include <poll.h>
#include <stdbool.h>
#include <stdio.h>
#include <string.h>
#include <sys/socket.h>
#include <sys/types.h>
#include <unistd.h>

#include "tx_api.h"

#include "core_mqtt.h"

#include "chip_posix.h"
#include "iof/threadx_mqtt.h"
#include "iof/iof.h"

/* How often the loop looks at the network and the flag. */
#define LOOP_MS 10
/* The longest a flag change waits to reach the device. */
#define CHECK_IN_PERIOD_MS 2000
/* How long the broker may take to answer, and how long after a lost connection the
 * firmware tries again. */
#define ANSWER_TIMEOUT_MS 5000
#define RECONNECT_MS 1000
#define KEEP_ALIVE_S 30

/* One priority for both threads, with no time slice. The Linux port suspends a thread
 * wherever it is, and one that waits for a lock of the C library that a suspended lower
 * one holds would wait for ever. */
#define APP_PRIORITY 10
#define AGENT_PRIORITY APP_PRIORITY
#define STACK_BYTES 16384

/* The operator's public key, made from IOF_OPERATOR_KEY by the build. */
static const uint8_t operator_key[] = {
#include "operator_key.inc"
};
/* The key ID the operator gave this key in IoF's [signer]. */
static const struct iof_key key = {.id = 1, .point = operator_key};

static struct iof_chip chip;
static struct iof_platform platform;
static struct iof_config config = {
    .platform = &platform,
    .firmware_version = "1.0.0",
    .hardware_revision = "r1",
    .keys = &key,
    .key_count = 1,
};

/* The topic root and device ID, from the command line, and the broker's address. */
static const char *root, *device_id;
static struct addrinfo *broker;

/* The transport's buffers: the firmware sizes them. */
static uint8_t report[IOF_THREADX_REPORT_SIZE];
static char topics[512];

/* coreMQTT's network context, its context and its buffers. */
struct NetworkContext {
    int socket;
};
static struct NetworkContext network = {-1};
static MQTTContext_t mqtt;
static uint8_t packet[IOF_RECEIVE_BUFFER_SIZE + 512];
static MQTTPubAckInfo_t outgoing[4], incoming[4];

/* The packet ID of the latest check-in, whose PUBACK the transport takes, and of the
 * SUBSCRIBE whose SUBACK is due. */
static uint16_t check_in_id, subscribe_id;
static bool subscribed, lost;
static volatile bool report_ready;

/* The command line's state folder and retained file. */
static char **paths;

/* Runs on the agent's thread or the application's: the application's loop sends. */
void iof_app_report_ready(void)
{
    report_ready = true;
}

/* Nothing to do: the loop reads the flag. */
void iof_app_flag_changed(enum iof_flag flag, enum iof_reason reason)
{
    (void)flag;
    (void)reason;
}

/* The socket calls never block, which would hold up the kernel's threads. */
static int32_t network_recv(NetworkContext_t *context, void *buffer, size_t len)
{
    ssize_t n = recv(context->socket, buffer, len, 0);

    if (n > 0)
        return (int32_t)n;
    return n < 0 && (errno == EAGAIN || errno == EINTR) ? 0 : -1;
}

static int32_t network_send(NetworkContext_t *context, const void *buffer, size_t len)
{
    ssize_t n = send(context->socket, buffer, len, MSG_NOSIGNAL);

    if (n >= 0)
        return (int32_t)n;
    return errno == EAGAIN || errno == EINTR ? 0 : -1;
}

static uint32_t now_ms(void)
{
    return (uint32_t)(tx_time_get() * (1000 / TX_TIMER_TICKS_PER_SECOND));
}

/* The transport's publish: a QoS 1 publish, not retained, whose packet ID is kept. */
static int publish_check_in(void *ctx, const char *topic, const uint8_t *payload, size_t len)
{
    (void)ctx;
    const MQTTPublishInfo_t message = {.qos = MQTTQoS1,
                                       .pTopicName = topic,
                                       .topicNameLength = (uint16_t)strlen(topic),
                                       .pPayload = payload,
                                       .payloadLength = len};
    uint16_t id = MQTT_GetPacketId(&mqtt);

    if (lost || MQTT_Publish(&mqtt, &message, id) != MQTTSuccess)
        return -1;
    check_in_id = id;
    return 0;
}

static void on_mqtt_event(MQTTContext_t *context, MQTTPacketInfo_t *info,
                          MQTTDeserializedInfo_t *event)
{
    (void)context;
    if ((info->type & 0xf0u) == MQTT_PACKET_TYPE_PUBLISH) {
        const MQTTPublishInfo_t *message = event->pPublishInfo;
        int rc = iof_threadx_mqtt_receive(message->pTopicName, message->topicNameLength,
                                           message->pPayload, message->payloadLength);

        if (rc != 0)
            printf("a message was dropped: %d\n", rc);
    } else if (info->type == MQTT_PACKET_TYPE_PUBACK && event->packetIdentifier == check_in_id) {
        iof_threadx_mqtt_published();
    } else if (info->type == MQTT_PACKET_TYPE_SUBACK && event->packetIdentifier == subscribe_id) {
        uint8_t *codes = NULL;
        size_t count = 0;

        subscribed = MQTT_GetSubAckStatusCodes(info, &codes, &count) == MQTTSuccess &&
                     count == 2 && codes[0] != MQTTSubAckFailure &&
                     codes[1] != MQTTSubAckFailure;
        lost = !subscribed;
    }
}

static void sleep_ms(uint32_t ms)
{
    (void)tx_thread_sleep(ms / (1000 / TX_TIMER_TICKS_PER_SECOND));
}

/* Opens a socket to the broker, without blocking. Returns it, or -1. */
static int open_socket(void)
{
    int fd = socket(broker->ai_family, broker->ai_socktype, broker->ai_protocol);

    if (fd < 0)
        return -1;
    if (fcntl(fd, F_SETFL, O_NONBLOCK) == 0) {
        int rc = connect(fd, broker->ai_addr, broker->ai_addrlen);
        struct pollfd ready = {.fd = fd, .events = POLLOUT};
        int error = 0;
        socklen_t size = sizeof error;
        uint32_t since = now_ms();

        while (rc != 0 && (errno == EINPROGRESS || errno == EINTR) &&
               now_ms() - since < ANSWER_TIMEOUT_MS) {
            if (poll(&ready, 1, 0) == 1) {
                rc = getsockopt(fd, SOL_SOCKET, SO_ERROR, &error, &size) == 0 && error == 0 ? 0
                                                                                             : -1;
                errno = error;
            } else {
                sleep_ms(LOOP_MS);
                errno = EINPROGRESS;
            }
        }
        if (rc == 0)
            return fd;
    }
    close(fd);
    return -1;
}

/* Connects and subscribes to the transport's two topics, as on every connection. */
static bool mqtt_connect(void)
{
    static const TransportInterface_t transport = {
        .recv = network_recv, .send = network_send, .pNetworkContext = &network};
    static const MQTTFixedBuffer_t buffer = {packet, sizeof packet};
    const MQTTConnectInfo_t connect = {.cleanSession = true,
                                       .pClientIdentifier = device_id,
                                       .clientIdentifierLength = (uint16_t)strlen(device_id),
                                       .keepAliveSeconds = KEEP_ALIVE_S};
    bool session_present;

    network.socket = open_socket();
    lost = subscribed = false;
    if (network.socket < 0 ||
        MQTT_Init(&mqtt, &transport, now_ms, on_mqtt_event, &buffer) != MQTTSuccess ||
        MQTT_InitStatefulQoS(&mqtt, outgoing, 4, incoming, 4) != MQTTSuccess ||
        MQTT_Connect(&mqtt, &connect, NULL, ANSWER_TIMEOUT_MS, &session_present) != MQTTSuccess)
        return false;

    const char *flag_sets = iof_threadx_mqtt_flag_set_topic();
    const char *refusals = iof_threadx_mqtt_refusal_topic();
    const MQTTSubscribeInfo_t both[] = {
        {MQTTQoS1, flag_sets, (uint16_t)strlen(flag_sets)},
        {MQTTQoS1, refusals, (uint16_t)strlen(refusals)},
    };

    subscribe_id = MQTT_GetPacketId(&mqtt);
    return MQTT_Subscribe(&mqtt, both, 2, subscribe_id) == MQTTSuccess;
}

/* The connection is gone: a check-in not acknowledged is given up, and stays pending. */
static void mqtt_close(void)
{
    if (network.socket >= 0)
        close(network.socket);
    network.socket = -1;
    subscribed = false;
    check_in_id = 0;
    iof_threadx_mqtt_gave_up();
}

/* Starts the agent and the transport. On failure every flag stays off. */
static bool agent_start(const char *state_dir, const char *retained_path)
{
    const struct iof_threadx_mqtt_config transport = {
        .publish = publish_check_in,
        .root = root,
        .device_id = device_id,
        .report_buf = report,
        .report_cap = sizeof report,
        .topic_buf = topics,
        .topic_cap = sizeof topics,
    };

    config.device_id = device_id;
    return chip_posix_open(&chip, state_dir, retained_path) == 0 &&
           iof_threadx_platform(&chip, &platform) == 0 && iof_init(&config) == 0 &&
           iof_threadx_mqtt_start(&transport, AGENT_PRIORITY) == 0;
}

static void app_thread(ULONG arg)
{
    bool linked = agent_start(paths[0], paths[1]);
    uint32_t checked_in = 0;
    bool shown = false;

    (void)arg;
    if (!linked)
        printf("the agent did not start: every flag reads off\n");
    printf("status-led: off\n");
    for (;;) {
        bool on = iof_flag_is_on(IOF_FLAG_STATUS_LED);

        if (on != shown) {
            shown = on;
            printf("status-led: %s\n", on ? "on" : "off");
        }
        /* The new behaviour ran and worked, so it ends its trial. */
        if (on)
            iof_flag_confirm(IOF_FLAG_STATUS_LED);

        if (linked && network.socket < 0) {
            if (mqtt_connect()) {
                checked_in = now_ms() - CHECK_IN_PERIOD_MS;
            } else {
                mqtt_close();
                sleep_ms(RECONNECT_MS);
            }
        } else if (linked) {
            MQTTStatus_t status = MQTT_ProcessLoop(&mqtt);

            if (lost || (status != MQTTSuccess && status != MQTTNeedMoreBytes)) {
                printf("the connection was lost\n");
                mqtt_close();
            } else if (subscribed &&
                       (report_ready || now_ms() - checked_in >= CHECK_IN_PERIOD_MS)) {
                /* Busy while the last check-in waits for its PUBACK: the next round. */
                if (iof_threadx_mqtt_check_in() != IOF_ERR_BUSY) {
                    report_ready = false;
                    checked_in = now_ms();
                }
            }
        }
        sleep_ms(LOOP_MS);
    }
}

void tx_application_define(void *first_unused_memory)
{
    static TX_THREAD app;
    static ULONG stack[STACK_BYTES / sizeof(ULONG)];
    static CHAR name[] = "app";

    (void)first_unused_memory;
    (void)tx_thread_create(&app, name, app_thread, 0, stack, sizeof stack, APP_PRIORITY,
                           APP_PRIORITY, TX_NO_TIME_SLICE, TX_AUTO_START);
}

int main(int argc, char **argv)
{
    static const struct addrinfo stream = {.ai_family = AF_UNSPEC, .ai_socktype = SOCK_STREAM};

    if (argc != 7) {
        fprintf(stderr,
                "usage: %s <broker-host> <broker-port> <topic-root> <device-id> <state-dir> "
                "<retained-file>\n",
                argv[0]);
        return 2;
    }
    setvbuf(stdout, NULL, _IOLBF, 0);
    /* Looked up before the kernel starts, whose tick would interrupt it. */
    if (getaddrinfo(argv[1], argv[2], &stream, &broker) != 0) {
        fprintf(stderr, "%s: no broker at %s port %s\n", argv[0], argv[1], argv[2]);
        return 2;
    }
    root = argv[3];
    device_id = argv[4];
    paths = &argv[5];
    tx_kernel_enter();
    return 2; /* not reached: the kernel never returns */
}
