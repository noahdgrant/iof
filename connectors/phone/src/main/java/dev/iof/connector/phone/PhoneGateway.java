package dev.iof.connector.phone;

import java.io.IOException;
import java.nio.ByteBuffer;
import java.nio.charset.CharacterCodingException;
import java.nio.charset.StandardCharsets;
import java.nio.file.Path;
import java.time.Clock;
import java.time.Duration;
import java.util.Arrays;
import java.util.Map;
import java.util.Set;
import java.util.concurrent.ConcurrentHashMap;
import java.util.logging.Logger;

/**
 * A phone as an IoF gateway (design/ble/v1.1.md, "The phone"). The app calls {@link #contact} for
 * each device it connects to and {@link #sync} when the phone gets a network. The gateway holds a
 * device's report until IoF takes it, and IoF's answer until the device is in range.
 *
 * <p>Every call blocks, on the radio or the network, so an app calls it off its main thread. Calls
 * for different devices may run at once.
 */
public final class PhoneGateway {

    private static final Logger LOG = Logger.getLogger(PhoneGateway.class.getName());

    private static final byte DELIVERED = 1;
    private static final byte REFUSED = 2;
    private static final byte CONTACT = 3;

    private final Settings settings;
    private final IofClient iof;
    private final Store store;
    private final Clock clock;
    private final Set<String> inContact = ConcurrentHashMap.newKeySet();
    /** One lock per device, so its calls to IoF stay in order and one at a time. */
    private final Map<String, Object> locks = new ConcurrentHashMap<>();

    /**
     * @param directory where the gateway holds reports and answers, private to the app. Only one
     *     gateway may use it at a time.
     * @param clock the clock that ages held answers, {@link Clock#systemUTC()} in an app
     */
    public PhoneGateway(Settings settings, Path directory, Clock clock) throws IOException {
        this.settings = settings;
        this.iof = new IofClient(settings);
        this.store = new Store(directory);
        this.clock = clock;
    }

    /**
     * Runs one contact with a connected device and closes the link. Returns after the linger passes
     * with no message from the device, or when the device goes.
     *
     * @throws IOException when the link or the phone's storage fails. Nothing is lost: what the
     *     device was not told stays held.
     */
    public void contact(GattLink link) throws IOException {
        try {
            String id = deviceId(link.readDeviceId());
            if (id == null) {
                LOG.warning("a device's ID cannot be one segment of a URL");
                return;
            }
            if (!inContact.add(id)) {
                return;
            }
            try {
                Frames.Reassembler reports = new Frames.Reassembler(settings.maxReportBytes);
                for (byte[] message = next(link, reports); message != null; message = next(link, reports)) {
                    synchronized (lock(id)) {
                        checkIn(link, id, message);
                    }
                }
            } finally {
                inContact.remove(id);
            }
        } finally {
            link.close();
        }
    }

    /**
     * Makes the calls to IoF that could not be made while a device was in contact, and holds the
     * answers for the devices.
     *
     * @return how many devices' calls still wait, 0 when IoF has them all
     */
    public int sync() throws IOException {
        for (String id : store.due()) {
            synchronized (lock(id)) {
                Store.Entry held = store.load(id);
                if (!held.due) {
                    continue;
                }
                try {
                    upload(held);
                } catch (IofClient.NoAnswer e) {
                    LOG.warning(e.getMessage());
                    if (!e.thisDeviceOnly) {
                        break;
                    }
                }
            }
        }
        return store.due().size();
    }

    /**
     * Why the gateway has stopped calling IoF, such as a revoked connector key, or {@code null}
     * while it calls. The app tells its user; a new gateway calls again.
     */
    public String haltedReason() {
        return iof.haltedReason();
    }

    private Object lock(String id) {
        return locks.computeIfAbsent(id, unused -> new Object());
    }

    /** The next whole message from Report within the linger, or {@code null}. */
    private byte[] next(GattLink link, Frames.Reassembler reports) throws IOException {
        long deadline = System.nanoTime() + settings.linger.toNanos();
        for (long left = settings.linger.toNanos(); left > 0; left = deadline - System.nanoTime()) {
            byte[] chunk = link.nextNotification(Duration.ofNanos(left));
            if (chunk == null) {
                break;
            }
            byte[] message = reports.push(chunk);
            if (message != null) {
                return message;
            }
        }
        return null;
    }

    /** Takes one message from a device, a report or no bytes, and tells the device what it can. */
    private void checkIn(GattLink link, String id, byte[] message) throws IOException {
        Store.Entry held = store.load(id);
        held.due = true;
        // A newer report has the changes of an older one the device was not told was delivered. No
        // report means the device has none pending, so a held one was delivered another way, and
        // sending it now could overwrite newer state in IoF.
        held.report = message.length > 0 ? message : null;
        // Held before the call, so an app that dies during it still has the report.
        store.save(held);
        boolean reached = false;
        try {
            upload(held);
            reached = true;
        } catch (IofClient.NoAnswer e) {
            LOG.warning(e.getMessage());
            if (clock.millis() - held.answeredAt > settings.holdAnswers.toMillis()) {
                held.answeredReport = null;
                held.flagSet = null;
            }
            if (Arrays.equals(held.answeredReport, held.report)) {
                held.report = null; // IoF has it already.
            }
        }
        // The device acts on Delivered and Refused for the report it has just sent, and no other.
        if (held.answeredReport != null && Arrays.equals(held.answeredReport, message)) {
            link.writeControl(new byte[] {held.refused ? REFUSED : DELIVERED});
        }
        held.answeredReport = null;
        if (held.flagSet != null) {
            int payload = Math.max(link.writeLimit() - 1, 1);
            for (byte[] chunk : Frames.chunks(held.flagSet, payload)) {
                link.writeFlagSet(chunk);
            }
            held.flagSet = null;
        } else if (reached && message.length == 0) {
            link.writeControl(new byte[] {CONTACT});
        }
        store.save(held);
    }

    /** Makes the call a held entry waits for, and holds IoF's answer. */
    private void upload(Store.Entry held) throws IOException, IofClient.NoAnswer {
        IofClient.Answer answer = iof.checkIn(held.deviceId, held.report);
        if (held.report != null) {
            held.answeredReport = held.report;
            held.refused = answer.refused;
        }
        held.report = null;
        held.due = false;
        held.flagSet = answer.flagSet;
        held.answeredAt = clock.millis();
        store.save(held);
    }

    /** The device ID, or {@code null} when it cannot be one segment of a URL. */
    private static String deviceId(byte[] bytes) {
        try {
            String id = StandardCharsets.UTF_8.newDecoder().decode(ByteBuffer.wrap(bytes)).toString();
            return id.isEmpty() || id.equals(".") || id.equals("..") ? null : id;
        } catch (CharacterCodingException e) {
            return null;
        }
    }
}
