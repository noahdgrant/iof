/* The LwM2M transport of the Zephyr package (protocol v1.1, LwM2M transport and reference
 * connector; IOF-84, IOF-123). It uses the application's own LwM2M client.
 *
 * It adds one object, CONFIG_IOF_LWM2M_OBJECT_ID, and creates its instance 0:
 * - resource 0, Flag Set, opaque, write. A set may arrive in blocks, written as protocol
 *   v1.2 says in the same section. Once all of it has arrived, the write is answered and
 *   the core checks it on the system work queue, so the firmware's flag callbacks run
 *   there. Acceptance or refusal comes in the report. A set larger than CONFIG_IOF_RECEIVE_BUFFER_SIZE is answered
 *   4.13, and a write that arrives while the core still checks the last set is answered
 *   5.00;
 * - resource 1, Report, opaque, read: the report last sent.
 *
 * The application passes its client's events to the transport: each registration event
 * to iof_lwm2m_rd_event and each observe event to iof_lwm2m_observe_event. */
#ifndef IOF_LWM2M_H
#define IOF_LWM2M_H

#include <zephyr/net/lwm2m.h>

/* What iof_lwm2m_report_send returns besides 0 and the codes of iof_core_report_take,
 * after those of iof/core.h. */
enum { IOF_ERR_BUSY = -5, IOF_ERR_SEND = -6 };

/* Pass every event of the application's lwm2m_ctx_event_cb_t. A completed registration
 * or registration update is server contact (iof_core_contact). On LwM2M 1.0 a completed
 * registration also ends the wait for a notification's acknowledgement, because a new
 * registration has a new observation. */
void iof_lwm2m_rd_event(enum lwm2m_rd_client_event event);

/* Pass every event of the application's lwm2m_observe_cb_t. On LwM2M 1.0 the
 * acknowledgement of a notification of the object delivers the report it carried
 * (iof_core_report_delivered); a timeout or a removed observer leaves it pending. On
 * LwM2M 1.1 it does nothing. */
void iof_lwm2m_observe_event(enum lwm2m_observe_event event, struct lwm2m_obj_path *path,
			     void *user_data);

/* Sends the pending report: by Send on LwM2M 1.1, delivered when the reply is 2.04; by a
 * notification of resource 1 on LwM2M 1.0, delivered when it is acknowledged. The
 * firmware calls it when its own policy says (IOF-101), such as from
 * iof_app_report_ready. A report sent while the client listens, before Queue Mode stops
 * it, saves the registration update that would come first, and with it a second download
 * of the flag set. A report not delivered stays pending for the next call.
 *
 * Returns 0 once the report is on its way; IOF_ERR_BUSY while the last one waits for its
 * reply or acknowledgement; IOF_ERR_SEND when the client refuses it, such as on 1.1 when
 * it is not registered or the server muted Send, or on 1.0 when the server does not
 * observe resource 1, so the firmware may send again once it does
 * (LWM2M_OBSERVE_EVENT_OBSERVER_ADDED); or a code of iof_core_report_take, such
 * as IOF_ERR_NO_REPORT when nothing waits, which sends nothing (IOF-19). A report larger
 * than CONFIG_IOF_LWM2M_REPORT_SIZE gives IOF_ERR_TOO_SMALL. */
int iof_lwm2m_report_send(void);

#endif
