package dev.iof.connector.phone.android;

import android.bluetooth.BluetoothDevice;
import android.bluetooth.BluetoothGatt;
import android.bluetooth.BluetoothGattCallback;
import android.bluetooth.BluetoothGattCharacteristic;
import android.bluetooth.BluetoothGattDescriptor;
import android.bluetooth.BluetoothGattService;
import android.bluetooth.BluetoothProfile;
import android.content.Context;
import dev.iof.connector.phone.GattLink;
import java.io.IOException;
import java.time.Duration;
import java.util.UUID;
import java.util.concurrent.BlockingQueue;
import java.util.concurrent.LinkedBlockingQueue;
import java.util.concurrent.TimeUnit;

/**
 * {@link GattLink} over Android's {@code BluetoothGatt}. It turns the callbacks into blocking calls,
 * one GATT operation at a time, so call it from one background thread. The app holds the permission
 * to connect ({@code BLUETOOTH_CONNECT} from Android 12).
 */
@SuppressWarnings({"deprecation", "MissingPermission"})
public final class AndroidGattLink implements GattLink {

    /** The Client Characteristic Configuration descriptor, which turns notifications on. */
    private static final UUID CCCD = UUID.fromString("00002902-0000-1000-8000-00805f9b34fb");

    /** The longest value ATT lets an attribute hold. */
    private static final int ATT_VALUE_MAX = 512;

    /** One finished operation: its status and what it read. */
    private static final class Done {
        final int status;
        final byte[] value;

        Done(int status, byte[] value) {
            this.status = status;
            this.value = value;
        }
    }

    /** Marks the end of the notifications: the device has gone. */
    private static final byte[] GONE = new byte[0];

    private final BlockingQueue<Done> done = new LinkedBlockingQueue<>();
    private final BlockingQueue<byte[]> notifications = new LinkedBlockingQueue<>();
    private final Duration timeout;
    private BluetoothGatt gatt;
    private BluetoothGattService service;
    private volatile int mtu = 23;
    private volatile boolean gone;
    private boolean subscribed;

    private AndroidGattLink(Duration timeout) {
        this.timeout = timeout;
    }

    /**
     * Connects to a device that advertises IoF's service.
     *
     * @param timeout how long each operation on the radio may take
     */
    public static AndroidGattLink connect(Context context, BluetoothDevice device, Duration timeout)
            throws IOException {
        AndroidGattLink link = new AndroidGattLink(timeout);
        link.gatt = device.connectGatt(context, false, link.callback(), BluetoothDevice.TRANSPORT_LE);
        if (link.gatt == null) {
            throw new IOException("cannot connect");
        }
        try {
            link.await("connect");
            link.begin(link.gatt.requestMtu(ATT_VALUE_MAX + 5), "ask for a larger MTU");
            link.begin(link.gatt.discoverServices(), "discover services");
            link.service = link.gatt.getService(SERVICE);
            if (link.service == null) {
                throw new IOException("the device lacks IoF's service");
            }
            return link;
        } catch (IOException e) {
            link.close();
            throw e;
        }
    }

    @Override
    public byte[] readDeviceId() throws IOException {
        return begin(gatt.readCharacteristic(characteristic(DEVICE_ID)), "read the device ID").value;
    }

    @Override
    public int writeLimit() {
        return Math.min(mtu - 3, ATT_VALUE_MAX);
    }

    @Override
    public byte[] nextNotification(Duration wait) throws IOException {
        if (!subscribed) {
            subscribe();
        }
        try {
            byte[] value = notifications.poll(wait.toNanos(), TimeUnit.NANOSECONDS);
            return value == GONE ? null : value;
        } catch (InterruptedException e) {
            Thread.currentThread().interrupt();
            throw new IOException("interrupted");
        }
    }

    @Override
    public void writeFlagSet(byte[] chunk) throws IOException {
        write(FLAG_SET, chunk);
    }

    @Override
    public void writeControl(byte[] value) throws IOException {
        write(CONTROL, value);
    }

    @Override
    public void close() {
        gone = true;
        gatt.disconnect();
        gatt.close();
    }

    private void subscribe() throws IOException {
        BluetoothGattCharacteristic report = characteristic(REPORT);
        BluetoothGattDescriptor configuration = report.getDescriptor(CCCD);
        if (configuration == null || !gatt.setCharacteristicNotification(report, true)) {
            throw new IOException("the device's reports cannot be subscribed to");
        }
        configuration.setValue(BluetoothGattDescriptor.ENABLE_NOTIFICATION_VALUE);
        begin(gatt.writeDescriptor(configuration), "subscribe to reports");
        subscribed = true;
    }

    private void write(UUID uuid, byte[] value) throws IOException {
        BluetoothGattCharacteristic characteristic = characteristic(uuid);
        characteristic.setWriteType(BluetoothGattCharacteristic.WRITE_TYPE_DEFAULT);
        characteristic.setValue(value);
        begin(gatt.writeCharacteristic(characteristic), "write");
    }

    private BluetoothGattCharacteristic characteristic(UUID uuid) throws IOException {
        BluetoothGattCharacteristic characteristic = service.getCharacteristic(uuid);
        if (characteristic == null) {
            throw new IOException("the device lacks the characteristic " + uuid);
        }
        return characteristic;
    }

    /** Waits for the operation just started, if the stack took it. */
    private Done begin(boolean started, String what) throws IOException {
        if (!started) {
            throw new IOException("the radio would not " + what);
        }
        return await(what);
    }

    private Done await(String what) throws IOException {
        try {
            Done next = gone ? null : done.poll(timeout.toNanos(), TimeUnit.NANOSECONDS);
            if (next == null || next.status != BluetoothGatt.GATT_SUCCESS) {
                // A late answer would be taken for the next operation's, so the link is over.
                gone = true;
                throw new IOException("failed to " + what
                        + (next == null ? ": no answer" : ": status " + next.status));
            }
            return next;
        } catch (InterruptedException e) {
            Thread.currentThread().interrupt();
            gone = true;
            throw new IOException("interrupted");
        }
    }

    private BluetoothGattCallback callback() {
        return new BluetoothGattCallback() {
            @Override
            public void onConnectionStateChange(BluetoothGatt unused, int status, int state) {
                if (state == BluetoothProfile.STATE_CONNECTED && status == BluetoothGatt.GATT_SUCCESS) {
                    done.add(new Done(status, null));
                } else if (state == BluetoothProfile.STATE_DISCONNECTED) {
                    done.add(new Done(BluetoothGatt.GATT_FAILURE, null));
                    notifications.add(GONE);
                }
            }

            @Override
            public void onMtuChanged(BluetoothGatt unused, int size, int status) {
                if (status == BluetoothGatt.GATT_SUCCESS) {
                    mtu = size;
                }
                // A refused MTU leaves the default, which works with smaller chunks.
                done.add(new Done(BluetoothGatt.GATT_SUCCESS, null));
            }

            @Override
            public void onServicesDiscovered(BluetoothGatt unused, int status) {
                done.add(new Done(status, null));
            }

            @Override
            public void onCharacteristicRead(
                    BluetoothGatt unused, BluetoothGattCharacteristic characteristic, int status) {
                done.add(new Done(status, copy(characteristic.getValue())));
            }

            @Override
            public void onCharacteristicWrite(
                    BluetoothGatt unused, BluetoothGattCharacteristic characteristic, int status) {
                done.add(new Done(status, null));
            }

            @Override
            public void onDescriptorWrite(BluetoothGatt unused, BluetoothGattDescriptor descriptor, int status) {
                done.add(new Done(status, null));
            }

            @Override
            public void onCharacteristicChanged(BluetoothGatt unused, BluetoothGattCharacteristic characteristic) {
                notifications.add(copy(characteristic.getValue()));
            }
        };
    }

    /** The stack reuses a characteristic's value, so a callback keeps its own copy. */
    private static byte[] copy(byte[] value) {
        return value == null ? new byte[0] : value.clone();
    }
}
