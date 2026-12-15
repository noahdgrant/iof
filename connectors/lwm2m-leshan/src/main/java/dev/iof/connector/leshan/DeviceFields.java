package dev.iof.connector.leshan;

import java.util.Map;

/**
 * Where you give IoF what your systems know about a device and the device does not, such as a
 * customer's tier: the values of the project's device fields defined as set by the connector,
 * which the check-in call carries as {@code fields}. Give yours to {@link IofClient}; until you
 * do, it uses {@link #NONE} and sends no fields.
 */
@FunctionalInterface
public interface DeviceFields {

    /** Knows no device's fields, so the check-in call leaves {@code fields} out. */
    DeviceFields NONE = deviceId -> null;

    /**
     * Returns the device's fields, each field's name and its value.
     *
     * <p>The client asks before each call to IoF for the device, so return every value you know
     * each time: IoF replaces what it had with them, and an empty map clears them. Return
     * {@code null}, or throw, when you can't find them out, such as when your database is down:
     * the call then leaves {@code fields} out and the device keeps the values it has. It runs on
     * the thread that makes the call, which is one of the executor's the connector was attached
     * with.
     *
     * @param deviceId the device ID, the device's LwM2M endpoint name
     */
    Map<String, String> of(String deviceId);
}
