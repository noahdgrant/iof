package dev.iof.connector.phone;

import java.io.Closeable;
import java.io.IOException;
import java.time.Duration;
import java.util.UUID;

/**
 * One connected device, as a GATT client sees IoF's service (design/ble/v1.1.md, "The service").
 * An app gives {@link PhoneGateway#contact} one of these over its platform's Bluetooth API. The
 * Android one is {@code AndroidGattLink}.
 */
public interface GattLink extends Closeable {

    /** IoF's service, which a device advertises while it wants contact. */
    UUID SERVICE = UUID.fromString("6f1f0001-5a3c-4c1e-9b7a-2d4e8c0a1f00");

    UUID DEVICE_ID = UUID.fromString("6f1f0002-5a3c-4c1e-9b7a-2d4e8c0a1f00");
    UUID FLAG_SET = UUID.fromString("6f1f0003-5a3c-4c1e-9b7a-2d4e8c0a1f00");
    UUID REPORT = UUID.fromString("6f1f0004-5a3c-4c1e-9b7a-2d4e8c0a1f00");
    UUID CONTROL = UUID.fromString("6f1f0005-5a3c-4c1e-9b7a-2d4e8c0a1f00");

    /** Reads the Device ID characteristic. */
    byte[] readDeviceId() throws IOException;

    /** The most bytes one write carries: the ATT MTU less 3. */
    int writeLimit();

    /**
     * The next value notified on Report, subscribing to it first if this connection has not.
     * {@code null} when none came within {@code timeout} or the device has gone.
     */
    byte[] nextNotification(Duration timeout) throws IOException;

    /** Writes one chunk to Flag Set, with response, and returns once the device has taken it. */
    void writeFlagSet(byte[] chunk) throws IOException;

    /** Writes to Control, with response. */
    void writeControl(byte[] value) throws IOException;

    /** Ends the connection. */
    @Override
    void close();
}
