package dev.iof.connector.phone;

import java.io.ByteArrayOutputStream;
import java.io.IOException;
import java.nio.charset.StandardCharsets;
import java.time.Duration;
import java.util.ArrayList;
import java.util.Arrays;
import java.util.List;
import java.util.concurrent.BlockingQueue;
import java.util.concurrent.LinkedBlockingQueue;
import java.util.concurrent.TimeUnit;

/**
 * A device's side of the IoF GATT service in memory, as design/ble/v1.1.md says: it notifies its
 * pending report (or no bytes) when a gateway subscribes, takes a flag set in chunks and refuses a
 * bad one as an ATT error would, and takes the control opcodes. It keeps its state across
 * connections. The chunks are written here from the design, not with the library's code.
 */
final class EmulatedDevice {

    /** What the device was sent. A flag set carries its bytes; a refusal carries none. */
    static final class Received {
        final byte[] flagSet;

        Received(byte[] flagSet) {
            this.flagSet = flagSet;
        }
    }

    private final byte[] id;
    private final int writeLimit;
    private byte[] pending;
    private byte[] inFlight;
    private Link link;

    /** Every flag set and refusal, in order. */
    final BlockingQueue<Received> received = new LinkedBlockingQueue<>();

    /** Every value written to Control, in order. */
    final List<Integer> controls = new ArrayList<>();

    /** How many writes the next connection takes before the link drops; negative for no drop. */
    volatile int dropAfterWrites = -1;

    /** Values a faulty device notifies, as they are, before its first message. */
    volatile List<byte[]> garbage = List.of();

    EmulatedDevice(String id) {
        this(id.getBytes(StandardCharsets.UTF_8), 23);
    }

    EmulatedDevice(byte[] id, int mtu) {
        this.id = id;
        this.writeLimit = mtu - 3;
    }

    /** The firmware makes a report, and sends it at once when a gateway is connected. */
    synchronized void report(byte[] report) {
        pending = report.clone();
        if (link != null) {
            link.notifyMessage(pending);
        }
    }

    synchronized byte[] pendingReport() {
        return pending == null ? null : pending.clone();
    }

    synchronized List<Integer> controls() {
        return new ArrayList<>(controls);
    }

    /** A gateway connects. */
    synchronized Link connect() {
        link = new Link();
        return link;
    }

    /** The next flag set, or null after {@code timeout}. */
    byte[] nextSet(Duration timeout) throws InterruptedException {
        Received next = received.poll(timeout.toMillis(), TimeUnit.MILLISECONDS);
        return next == null ? null : next.flagSet;
    }

    final class Link implements GattLink {
        private final BlockingQueue<byte[]> notifications = new LinkedBlockingQueue<>();
        private final ByteArrayOutputStream set = new ByteArrayOutputStream();
        private boolean setOpen;
        private boolean subscribed;
        private int writes;
        volatile boolean closed;

        @Override
        public byte[] readDeviceId() {
            return id.clone();
        }

        @Override
        public int writeLimit() {
            return writeLimit;
        }

        @Override
        public byte[] nextNotification(Duration timeout) throws IOException {
            synchronized (EmulatedDevice.this) {
                if (!subscribed) {
                    subscribed = true;
                    inFlight = null;
                    notifications.addAll(garbage);
                    notifyMessage(pending == null ? new byte[0] : pending);
                }
            }
            try {
                return notifications.poll(timeout.toNanos(), TimeUnit.NANOSECONDS);
            } catch (InterruptedException e) {
                Thread.currentThread().interrupt();
                throw new IOException("interrupted");
            }
        }

        private void notifyMessage(byte[] message) {
            if (message.length > 0) {
                inFlight = message.clone();
            }
            int payload = writeLimit - 1;
            int sent = 0;
            do {
                int piece = Math.min(payload, message.length - sent);
                byte[] chunk = new byte[piece + 1];
                chunk[0] = (byte) ((sent == 0 ? 1 : 0) | (sent + piece == message.length ? 2 : 0));
                System.arraycopy(message, sent, chunk, 1, piece);
                notifications.add(chunk);
                sent += piece;
            } while (sent < message.length);
        }

        private void write(byte[] value) throws IOException {
            if (closed || (dropAfterWrites >= 0 && writes >= dropAfterWrites)) {
                dropAfterWrites = -1;
                closed = true;
                throw new IOException("the link dropped");
            }
            writes++;
            if (value.length > writeLimit) {
                throw new IOException("ATT error: the value is longer than a write carries");
            }
        }

        @Override
        public void writeFlagSet(byte[] chunk) throws IOException {
            synchronized (EmulatedDevice.this) {
                write(chunk);
                if (chunk.length == 0 || (chunk[0] & ~3) != 0) {
                    throw new IOException("ATT error: malformed chunk");
                }
                if ((chunk[0] & 1) != 0) {
                    set.reset();
                    setOpen = true;
                }
                if (!setOpen) {
                    throw new IOException("ATT error: a chunk of no message");
                }
                set.write(chunk, 1, chunk.length - 1);
                if ((chunk[0] & 2) != 0) {
                    setOpen = false;
                    received.add(new Received(set.toByteArray()));
                }
            }
        }

        @Override
        public void writeControl(byte[] value) throws IOException {
            synchronized (EmulatedDevice.this) {
                write(value);
                if (value.length != 1 || value[0] < 1 || value[0] > 3) {
                    throw new IOException("ATT error: not an opcode");
                }
                controls.add((int) value[0]);
                if (value[0] == 1) {
                    if (inFlight != null && Arrays.equals(inFlight, pending)) {
                        pending = null;
                    }
                    inFlight = null;
                } else if (value[0] == 2) {
                    inFlight = null;
                    received.add(new Received(null));
                }
            }
        }

        @Override
        public void close() {
            synchronized (EmulatedDevice.this) {
                closed = true;
                if (link == this) {
                    link = null;
                }
            }
        }
    }
}
