package dev.iof.connector.phone;

import java.util.Map;

/**
 * Where your app gives IoF what it knows about a device and the device does not, such as the
 * site the phone's user works at: the values of the project's device fields defined as set by
 * the connector, which the check-in call carries as {@code fields}. Give yours to
 * {@link Settings.Builder#deviceFields}; until you do, the gateway uses {@link #NONE} and sends
 * no fields.
 */
public interface DeviceFields {

    /** Knows no device's fields, so the check-in call leaves {@code fields} out. */
    DeviceFields NONE = new DeviceFields() {
        @Override
        public Map<String, String> of(String deviceId) {
            return null;
        }
    };

    /**
     * Returns the device's fields, each field's name and its value.
     *
     * <p>The gateway asks before each call to IoF for the device, which can be long after the
     * device was in range, so return every value you know each time: IoF replaces what it had
     * with them, and an empty map clears them. Return {@code null}, or throw, when you can't find
     * them out, such as when the phone cannot reach your own service: the call then leaves
     * {@code fields} out and the device keeps the values it has. It runs on the thread that called
     * {@link PhoneGateway#contact} or {@link PhoneGateway#sync}.
     */
    Map<String, String> of(String deviceId);
}
