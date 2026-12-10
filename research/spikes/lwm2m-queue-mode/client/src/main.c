/*
 * Spike: a private LwM2M object carrying a flag set (resource 0, write) and a
 * report (resource 1, read and observable), on a Queue Mode client.
 *
 * The flag set is opaque bytes. The report is the text "got <len> sum <sum>",
 * so the server can tell that every byte arrived. On LwM2M 1.1 the report goes
 * by Send; on 1.0 by a notification to the server's observation.
 *
 * Throwaway code: it answers a question for the protocol design, and the
 * transport in agent/zephyr replaces it.
 */

#include <stdio.h>
#include <string.h>

#include <zephyr/kernel.h>
#include <zephyr/logging/log.h>
#include <zephyr/net/lwm2m.h>

#include "lwm2m_object.h"
#include "lwm2m_engine.h"

LOG_MODULE_REGISTER(spike, LOG_LEVEL_INF);

#define OBJ_ID      CONFIG_SPIKE_OBJECT_ID
#define RES_FLAGSET 0
#define RES_REPORT  1

static struct lwm2m_ctx client;

/* Engine-side buffers. A block-wise write lands one block at a time. */
static uint8_t flag_set_block[CONFIG_LWM2M_COAP_BLOCK_SIZE];
static char report[64];

/* What the transport assembles from the blocks. */
static uint8_t flag_set[CONFIG_SPIKE_FLAG_SET_MAX];
static size_t flag_set_len;

static struct lwm2m_engine_obj obj;
static struct lwm2m_engine_obj_field fields[] = {
	OBJ_FIELD_DATA(RES_FLAGSET, W, OPAQUE),
	OBJ_FIELD_DATA(RES_REPORT, R, OPAQUE),
};
static struct lwm2m_engine_obj_inst inst;
static struct lwm2m_engine_res res[ARRAY_SIZE(fields)];
static struct lwm2m_engine_res_inst res_inst[ARRAY_SIZE(fields)];

static void report_work_fn(struct k_work *work);
static K_WORK_DELAYABLE_DEFINE(report_work, report_work_fn);

static int flag_set_written(uint16_t obj_inst_id, uint16_t res_id, uint16_t res_inst_id,
			    uint8_t *data, uint16_t data_len, bool last_block, size_t total_size,
			    size_t offset)
{
	ARG_UNUSED(obj_inst_id);
	ARG_UNUSED(res_id);
	ARG_UNUSED(res_inst_id);

	if (offset + data_len > sizeof(flag_set)) {
		LOG_ERR("flag set too large: offset %zu len %u", offset, data_len);
		return -EFBIG;
	}
	memcpy(&flag_set[offset], data, data_len);
	LOG_INF("flag set block: offset %zu len %u total %zu last %d", offset, data_len,
		total_size, last_block);

	/* A write that is not block-wise has total_size 0 and last_block false. */
	if (total_size == 0 || last_block) {
		flag_set_len = offset + data_len;
		LOG_INF("flag set complete: %zu bytes", flag_set_len);
		k_work_reschedule(&report_work, K_SECONDS(CONFIG_SPIKE_REPORT_DELAY_S));
	}
	return 0;
}

static struct lwm2m_engine_obj_inst *obj_create(uint16_t obj_inst_id)
{
	int i = 0;
	int j = 0;

	if (obj_inst_id != 0 || inst.obj) {
		return NULL;
	}
	init_res_instance(res_inst, ARRAY_SIZE(res_inst));
	INIT_OBJ_RES(RES_FLAGSET, res, i, res_inst, j, 1, false, true, flag_set_block,
		     sizeof(flag_set_block), NULL, NULL, NULL, flag_set_written, NULL);
	INIT_OBJ_RES_LEN(RES_REPORT, res, i, res_inst, j, 1, false, true, report, sizeof(report),
			 0, NULL, NULL, NULL, NULL, NULL);
	inst.resources = res;
	inst.resource_count = i;
	return &inst;
}

static int obj_init(void)
{
	obj.obj_id = OBJ_ID;
	obj.version_major = 1;
	obj.version_minor = 0;
	obj.is_core = false;
	obj.fields = fields;
	obj.field_count = ARRAY_SIZE(fields);
	obj.max_instance_count = 1;
	obj.create_cb = obj_create;
	lwm2m_register_obj(&obj);
	return 0;
}
LWM2M_OBJ_INIT(obj_init);

#if defined(CONFIG_LWM2M_VERSION_1_1)
static void send_done(enum lwm2m_send_status status)
{
	if (status == LWM2M_SEND_STATUS_SUCCESS) {
		LOG_INF("SPIKE report delivered by send");
	} else {
		LOG_ERR("SPIKE report send failed: %d", status);
	}
}
#endif

static void report_work_fn(struct k_work *work)
{
	uint32_t sum = 0;

	ARG_UNUSED(work);
	for (size_t k = 0; k < flag_set_len; k++) {
		sum += flag_set[k];
	}
	int n = snprintf(report, sizeof(report), "got %zu sum %u", flag_set_len, sum);

	/* Setting the value notifies any observer of the resource (the 1.0 path). */
	lwm2m_set_opaque(&LWM2M_OBJ(OBJ_ID, 0, RES_REPORT), report, n);
	LOG_INF("report ready: %s", report);

#if defined(CONFIG_LWM2M_VERSION_1_1)
	const struct lwm2m_obj_path path[] = {LWM2M_OBJ(OBJ_ID, 0, RES_REPORT)};
	int ret = lwm2m_send_cb(&client, path, ARRAY_SIZE(path), send_done);

	if (ret < 0) {
		LOG_ERR("SPIKE lwm2m_send_cb: %d", ret);
	}
#endif
}

static void rd_event(struct lwm2m_ctx *ctx, enum lwm2m_rd_client_event event)
{
	ARG_UNUSED(ctx);
	switch (event) {
	case LWM2M_RD_CLIENT_EVENT_REGISTRATION_COMPLETE:
		LOG_INF("SPIKE event: registration complete");
		break;
	case LWM2M_RD_CLIENT_EVENT_REG_UPDATE_COMPLETE:
		LOG_INF("SPIKE event: update complete");
		break;
	case LWM2M_RD_CLIENT_EVENT_REG_UPDATE:
		LOG_INF("SPIKE event: update sent");
		break;
	case LWM2M_RD_CLIENT_EVENT_QUEUE_MODE_RX_OFF:
		LOG_INF("SPIKE event: queue mode rx off");
		break;
	default:
		LOG_INF("SPIKE event: %d", event);
		break;
	}
}

static void observe_event(enum lwm2m_observe_event event, struct lwm2m_obj_path *path,
			  void *user_data)
{
	ARG_UNUSED(user_data);
	if (path->obj_id != OBJ_ID) {
		return;
	}
	switch (event) {
	case LWM2M_OBSERVE_EVENT_OBSERVER_ADDED:
		LOG_INF("SPIKE observer added: /%u/%u/%u", path->obj_id, path->obj_inst_id,
			path->res_id);
		break;
	case LWM2M_OBSERVE_EVENT_OBSERVER_REMOVED:
		LOG_INF("SPIKE observer removed");
		break;
	case LWM2M_OBSERVE_EVENT_NOTIFY_ACK:
		LOG_INF("SPIKE report delivered by notify");
		break;
	case LWM2M_OBSERVE_EVENT_NOTIFY_TIMEOUT:
		LOG_ERR("SPIKE notify timed out");
		break;
	}
}

int main(void)
{
	lwm2m_set_string(&LWM2M_OBJ(0, 0, 0), CONFIG_SPIKE_SERVER_URI);
	lwm2m_set_u8(&LWM2M_OBJ(0, 0, 1), 0);
	lwm2m_set_u8(&LWM2M_OBJ(0, 0, 2), 3); /* NoSec: a spike on localhost */
	lwm2m_set_u16(&LWM2M_OBJ(0, 0, 10), CONFIG_LWM2M_SERVER_DEFAULT_SSID);
	lwm2m_set_u16(&LWM2M_OBJ(1, 0, 0), CONFIG_LWM2M_SERVER_DEFAULT_SSID);

	int ret = lwm2m_create_object_inst(&LWM2M_OBJ(OBJ_ID, 0));

	if (ret < 0) {
		LOG_ERR("create /%d/0: %d", OBJ_ID, ret);
		return 0;
	}

	client.sock_fd = -1;
	ret = lwm2m_rd_client_start(&client, CONFIG_SPIKE_ENDPOINT, 0, rd_event, observe_event);
	if (ret < 0) {
		LOG_ERR("rd_client_start: %d", ret);
	}
	return 0;
}
