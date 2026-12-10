/* The LwM2M transport (design/protocol.md, LwM2M transport and reference connector). */
#include "iof/lwm2m.h"

#include "iof/core.h"

#include <errno.h>
#include <string.h>

#include <zephyr/kernel.h>
#include <zephyr/logging/log.h>
#include <zephyr/net/lwm2m.h>
#include <zephyr/sys/atomic.h>

/* A private object needs Zephyr's internal LwM2M headers, which carry no API promise. */
#include "lwm2m_engine.h"
#include "lwm2m_object.h"
#include "lwm2m_observation.h"
#include "lwm2m_registry.h"

LOG_MODULE_REGISTER(iof_lwm2m, CONFIG_LWM2M_LOG_LEVEL);

#define OBJECT_ID CONFIG_IOF_LWM2M_OBJECT_ID
#define RES_FLAG_SET 0
#define RES_REPORT 1

static struct lwm2m_engine_obj object;
static struct lwm2m_engine_obj_field fields[] = {
	OBJ_FIELD_DATA(RES_FLAG_SET, W, OPAQUE),
	OBJ_FIELD_DATA(RES_REPORT, R, OPAQUE),
};
static struct lwm2m_engine_obj_inst instance;
static struct lwm2m_engine_res resources[ARRAY_SIZE(fields)];
static struct lwm2m_engine_res_inst resource_instances[ARRAY_SIZE(fields)];

/* The engine hands a write to resource 0 over in pieces of at most this buffer. */
static uint8_t write_piece[CONFIG_LWM2M_COAP_BLOCK_SIZE];
/* The flag set as its pieces arrive, then while the core checks it. */
static uint8_t flag_set[CONFIG_IOF_RECEIVE_BUFFER_SIZE];
static size_t flag_set_len;
/* Set from the last piece of a set until the core has checked it. */
static atomic_t checking;

/* Resource 1's value, which Send and Notify carry, and the report taken before it
 * becomes that value, so the engine never reads a report half written. */
static uint8_t report_value[CONFIG_IOF_LWM2M_REPORT_SIZE];
static uint8_t report_taken[CONFIG_IOF_LWM2M_REPORT_SIZE];

/* A report sent and not yet replied to or acknowledged, and its sequence number. The
 * lock is never held across a call into the engine, whose thread calls back here. */
static struct k_spinlock lock;
static bool in_flight;
static uint32_t in_flight_sequence;

static void check_flag_set(struct k_work *work)
{
	ARG_UNUSED(work);
	/* The report carries the result. */
	(void)iof_core_receive(flag_set, flag_set_len);
	atomic_clear(&checking);
}
static K_WORK_DEFINE(check_work, check_flag_set);

static int flag_set_written(uint16_t obj_inst_id, uint16_t res_id, uint16_t res_inst_id,
			    uint8_t *data, uint16_t data_len, bool last_block, size_t total_size,
			    size_t offset)
{
	ARG_UNUSED(obj_inst_id);
	ARG_UNUSED(res_id);
	ARG_UNUSED(res_inst_id);

	if (atomic_get(&checking)) {
		return -EBUSY;
	}
	if (total_size > sizeof(flag_set) || offset + data_len > sizeof(flag_set)) {
		return -EFBIG;
	}
	memcpy(&flag_set[offset], data, data_len);
	if (last_block) {
		flag_set_len = offset + data_len;
		atomic_set(&checking, 1);
		k_work_submit(&check_work);
	}
	return 0;
}

static struct lwm2m_engine_obj_inst *create_instance(uint16_t obj_inst_id)
{
	int i = 0;
	int j = 0;

	if (obj_inst_id != 0 || instance.obj != NULL) {
		return NULL;
	}
	init_res_instance(resource_instances, ARRAY_SIZE(resource_instances));
	INIT_OBJ_RES(RES_FLAG_SET, resources, i, resource_instances, j, 1, false, true,
		     write_piece, sizeof(write_piece), NULL, NULL, NULL, flag_set_written, NULL);
	INIT_OBJ_RES_LEN(RES_REPORT, resources, i, resource_instances, j, 1, false, true,
			 report_value, sizeof(report_value), 0, NULL, NULL, NULL, NULL, NULL);
	instance.resources = resources;
	instance.resource_count = i;
	return &instance;
}

static int register_object(void)
{
	struct lwm2m_engine_obj_inst *created;

	object.obj_id = OBJECT_ID;
	object.version_major = 1;
	object.version_minor = 0;
	object.is_core = false;
	object.fields = fields;
	object.field_count = ARRAY_SIZE(fields);
	object.max_instance_count = 1;
	object.create_cb = create_instance;
	lwm2m_register_obj(&object);
	return lwm2m_create_obj_inst(OBJECT_ID, 0, &created);
}
LWM2M_OBJ_INIT(register_object);

/* The report in flight got its answer: delivered or not. */
static void finish(bool delivered)
{
	k_spinlock_key_t key = k_spin_lock(&lock);
	bool was_in_flight = in_flight;
	uint32_t sequence = in_flight_sequence;

	in_flight = false;
	k_spin_unlock(&lock, key);
	if (was_in_flight && delivered) {
		iof_core_report_delivered(sequence);
	}
}

#if defined(CONFIG_LWM2M_VERSION_1_1)
static void send_replied(enum lwm2m_send_status status)
{
	finish(status == LWM2M_SEND_STATUS_SUCCESS);
}
#endif

#if !defined(CONFIG_LWM2M_VERSION_1_1)
/* Whether the server observes the object. Its only instance is 0 and its only readable
 * resource is the report, so any such observation covers the report. A notification no
 * one observes goes nowhere, and no acknowledgement or timeout would ever answer it. */
static bool observed(void)
{
	struct lwm2m_ctx *ctx = lwm2m_rd_client_ctx();
	struct observe_node *obs;
	struct lwm2m_obj_path_list *entry;
	bool found = false;

	if (ctx == NULL) {
		return false;
	}
	lwm2m_client_lock(ctx);
	SYS_SLIST_FOR_EACH_CONTAINER(&ctx->observer, obs, node) {
		SYS_SLIST_FOR_EACH_CONTAINER(&obs->path_list, entry, node) {
			found = found || entry->path.obj_id == OBJECT_ID;
		}
	}
	lwm2m_client_unlock(ctx);
	return found;
}
#endif

/* Makes the taken report resource 1's value and sends it. */
static int publish(size_t len)
{
	const struct lwm2m_obj_path path = LWM2M_OBJ(OBJECT_ID, 0, RES_REPORT);
	int rc;

#if defined(CONFIG_LWM2M_VERSION_1_1)
	rc = lwm2m_set_opaque(&path, (const char *)report_taken, (uint16_t)len);
	if (rc == 0) {
		rc = lwm2m_send_cb(lwm2m_rd_client_ctx(), &path, 1, send_replied);
	}
#else
	rc = observed() ? lwm2m_set_opaque(&path, (const char *)report_taken, (uint16_t)len)
			: -ENOENT;
	/* A value the same as before is no change to the engine, so it would not notify. */
	if (rc == 0) {
		rc = lwm2m_notify_observer_path(&path);
	}
#endif
	if (rc < 0) {
		LOG_WRN("report not sent: %d", rc);
		return IOF_ERR_SEND;
	}
	return 0;
}

int iof_lwm2m_report_send(void)
{
	k_spinlock_key_t key = k_spin_lock(&lock);

	if (in_flight) {
		k_spin_unlock(&lock, key);
		return IOF_ERR_BUSY;
	}
	in_flight = true;
	k_spin_unlock(&lock, key);

	size_t len;
	uint32_t sequence;
	int rc = iof_core_report_take(report_taken, sizeof(report_taken), &len, &sequence);

	if (rc == 0) {
		/* Recorded before the report leaves, so its answer finds it. */
		key = k_spin_lock(&lock);
		in_flight_sequence = sequence;
		k_spin_unlock(&lock, key);
		rc = publish(len);
	}
	if (rc != 0) {
		finish(false);
	}
	return rc;
}

void iof_lwm2m_rd_event(enum lwm2m_rd_client_event event)
{
	switch (event) {
	case LWM2M_RD_CLIENT_EVENT_REGISTRATION_COMPLETE:
#if !defined(CONFIG_LWM2M_VERSION_1_1)
		/* The notification waiting for an acknowledgement belonged to the old
		 * registration's observation. */
		finish(false);
#endif
		iof_core_contact();
		break;
	case LWM2M_RD_CLIENT_EVENT_REG_UPDATE_COMPLETE:
		iof_core_contact();
		break;
	default:
		break;
	}
}

void iof_lwm2m_observe_event(enum lwm2m_observe_event event, struct lwm2m_obj_path *path,
			     void *user_data)
{
	ARG_UNUSED(user_data);
#if defined(CONFIG_LWM2M_VERSION_1_1)
	ARG_UNUSED(event);
	ARG_UNUSED(path);
#else
	if (path == NULL || path->obj_id != OBJECT_ID) {
		return;
	}
	switch (event) {
	case LWM2M_OBSERVE_EVENT_NOTIFY_ACK:
		finish(true);
		break;
	case LWM2M_OBSERVE_EVENT_NOTIFY_TIMEOUT:
	case LWM2M_OBSERVE_EVENT_OBSERVER_REMOVED:
		finish(false);
		break;
	default:
		break;
	}
#endif
}
