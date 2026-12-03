package dev.iof.connector.leshan;

import java.time.Instant;
import java.util.ArrayDeque;
import java.util.Collection;
import java.util.Deque;
import java.util.Map;
import java.util.Objects;
import java.util.concurrent.ConcurrentHashMap;
import java.util.concurrent.Executor;
import java.util.concurrent.RejectedExecutionException;
import java.util.function.UnaryOperator;
import org.eclipse.leshan.core.LwM2m.LwM2mVersion;
import org.eclipse.leshan.core.model.ObjectModel;
import org.eclipse.leshan.core.model.ResourceModel;
import org.eclipse.leshan.core.node.LwM2mNode;
import org.eclipse.leshan.core.node.LwM2mPath;
import org.eclipse.leshan.core.node.LwM2mSingleResource;
import org.eclipse.leshan.core.node.TimestampedLwM2mNodes;
import org.eclipse.leshan.core.observation.CompositeObservation;
import org.eclipse.leshan.core.observation.Observation;
import org.eclipse.leshan.core.observation.SingleObservation;
import org.eclipse.leshan.core.request.ContentFormat;
import org.eclipse.leshan.core.request.ObserveRequest;
import org.eclipse.leshan.core.request.SendRequest;
import org.eclipse.leshan.core.request.WriteRequest;
import org.eclipse.leshan.core.response.ObserveCompositeResponse;
import org.eclipse.leshan.core.response.ObserveResponse;
import org.eclipse.leshan.server.LeshanServer;
import org.eclipse.leshan.server.observation.ObservationListener;
import org.eclipse.leshan.server.registration.Registration;
import org.eclipse.leshan.server.registration.RegistrationListener;
import org.eclipse.leshan.server.registration.RegistrationUpdate;
import org.eclipse.leshan.server.send.SendListener;
import org.slf4j.Logger;
import org.slf4j.LoggerFactory;

/**
 * The reference connector: it carries flag sets from IoF to devices on a Leshan server and
 * their reports back, as the protocol design's connector interface and LwM2M transport say.
 *
 * <p>It calls IoF only for a device whose registration lists the configured object, at each
 * registration and registration update, and for each report the device sends by Send
 * (LwM2M 1.1) or Notify on the Report resource (LwM2M 1.0), which it observes after each
 * 1.0 registration. A flag set in IoF's answer is written to the device's Flag Set resource
 * while the device is reachable. A report is kept until IoF answers 200 or 400, and one
 * device's reports go to IoF in order, one request at a time. When IoF refuses the
 * connector key, the connector stops calling IoF and logs an error.
 *
 * <p>The device ID IoF is called with is the device's LwM2M endpoint name, so the firmware
 * must give the agent its endpoint name as its device ID. When the two differ, IoF answers
 * 400 to every report, because the report names another device, and the connector drops
 * them. A device whose endpoint name is empty, {@code .} or {@code ..} is not served, as
 * {@link IofClient#checkIn} explains.
 *
 * <p>After IoF refuses the connector key, the connector keeps what it holds until
 * {@link #resume} gives it a key IoF accepts.
 */
public final class IofConnector {

    /** The Flag Set resource: opaque, write. */
    public static final int FLAG_SET = 0;
    /** The Report resource: opaque, read, observable. */
    public static final int REPORT = 1;

    private static final Logger LOG = LoggerFactory.getLogger(IofConnector.class);

    private final LeshanServer server;
    private final int objectId;
    private final LwM2mPath reportPath;
    private volatile CheckIn iof;
    private final Executor executor;
    private final Map<String, Device> devices = new ConcurrentHashMap<>();
    private volatile boolean stopped;

    /** The check-in call, as {@link IofClient#checkIn} makes it. */
    interface CheckIn {
        IofClient.Answer checkIn(String deviceId, byte[] report);
    }

    private IofConnector(LeshanServer server, int objectId, CheckIn iof, Executor executor) {
        this.server = server;
        this.objectId = objectId;
        this.reportPath = new LwM2mPath(objectId, 0, REPORT);
        this.iof = iof;
        this.executor = executor;
    }

    /**
     * The IoF object's model. Add it to the Leshan server's model provider, so Leshan can
     * write the Flag Set resource and read the Report resource.
     */
    public static ObjectModel objectModel(int objectId) {
        return new ObjectModel(objectId, "IoF", "Flag set and report", "1.0", false, false,
                new ResourceModel(FLAG_SET, "Flag Set", ResourceModel.Operations.W, false, true,
                        ResourceModel.Type.OPAQUE, "", "", ""),
                new ResourceModel(REPORT, "Report", ResourceModel.Operations.R, false, true,
                        ResourceModel.Type.OPAQUE, "", "", ""));
    }

    /**
     * Attaches a connector to a Leshan server, before or after it starts.
     *
     * @param objectId the LwM2M object ID the firmware developer chose for IoF
     * @param iof the IoF server's check-in call
     * @param executor where calls to IoF run. Each call can block for as long as the
     *        client's timeout and retries allow, so give it threads of its own rather than
     *        Leshan's
     */
    public static IofConnector attach(LeshanServer server, int objectId, IofClient iof, Executor executor) {
        return attach(server, objectId, Objects.requireNonNull(iof, "iof")::checkIn, executor);
    }

    static IofConnector attach(LeshanServer server, int objectId, CheckIn iof, Executor executor) {
        IofConnector connector = new IofConnector(Objects.requireNonNull(server, "server"), objectId,
                Objects.requireNonNull(iof, "iof"), Objects.requireNonNull(executor, "executor"));
        server.getRegistrationService().addListener(connector.new Registrations());
        server.getObservationService().addListener(connector.new Notifications());
        server.getSendService().addListener(connector.new Sends());
        return connector;
    }

    /**
     * Starts calling IoF again after it refused the connector key, with a client that holds a
     * key IoF accepts. Each device's kept reports go to IoF, in order, as if it had checked in.
     */
    public void resume(IofClient iof) {
        this.iof = Objects.requireNonNull(iof, "iof")::checkIn;
        stopped = false;
        for (String endpoint : devices.keySet()) {
            Device device = devices.computeIfPresent(endpoint, (key, held) -> held.dueCheckIn());
            if (device != null) {
                device.start();
            }
        }
    }

    /** True while the connector holds state for the device: kept reports or a call due. */
    boolean holds(String endpoint) {
        return devices.containsKey(endpoint);
    }

    private boolean listsObject(Registration registration) {
        return registration.getSupportedObject().containsKey(objectId);
    }

    /** True when the device lists the object and its endpoint name can be a device ID. */
    private boolean serves(Registration registration) {
        if (!listsObject(registration)) {
            return false;
        }
        if (!IofClient.isDeviceId(registration.getEndpoint())) {
            LOG.warn("Device \"{}\" is not served: an endpoint name that is empty, . or .. cannot be a "
                    + "device ID", registration.getEndpoint());
            return false;
        }
        return true;
    }

    private void checkIn(Registration registration) {
        if (serves(registration)) {
            change(registration.getEndpoint(), Device::dueCheckIn);
        }
    }

    private void received(Registration registration, LwM2mNode node) {
        if (!(node instanceof LwM2mSingleResource) || !serves(registration)) {
            return;
        }
        Object value = ((LwM2mSingleResource) node).getValue();
        // An empty Report resource means there is nothing to report.
        if (value instanceof byte[] && ((byte[]) value).length > 0) {
            byte[] report = (byte[]) value;
            change(registration.getEndpoint(), device -> device.add(report));
        }
    }

    /**
     * Changes the device's state in the map's lock for its endpoint, then starts a drain.
     * {@code unregistered} forgets a device in the same lock, so a change never lands on a
     * device that has been forgotten, where nothing would ever send it.
     */
    private void change(String endpoint, UnaryOperator<Device> change) {
        devices.compute(endpoint, (key, held) -> change.apply(held == null ? new Device(key) : held)).start();
    }

    private void observeReport(Registration registration) {
        if (!registration.getLwM2mVersion().olderThan(LwM2mVersion.V1_1) || !serves(registration)) {
            return;
        }
        server.send(registration, new ObserveRequest(objectId, 0, REPORT), response -> {
            if (response.isSuccess()) {
                received(registration, response.getContent());
            } else {
                LOG.warn("Device {} refused observation of its report: {}", registration.getEndpoint(),
                        response.getCode());
            }
        }, error -> LOG.warn("Observing device {}'s report failed: {}", registration.getEndpoint(),
                error.toString()));
    }

    private void deliver(String endpoint, byte[] flagSet) {
        Registration registration = server.getRegistrationService().getByEndpoint(endpoint);
        if (registration == null || !listsObject(registration)) {
            LOG.warn("Device {} is no longer registered with the IoF object, so its flag set waits for "
                    + "its next check-in", endpoint);
            return;
        }
        // Opaque works on both LwM2M versions; Leshan would pick TLV, which a 1.1 Zephyr
        // build may leave out.
        server.send(registration, new WriteRequest(ContentFormat.OPAQUE, objectId, 0, FLAG_SET, flagSet),
                response -> {
                    if (!response.isSuccess()) {
                        LOG.warn("Device {} refused its flag set: {}", endpoint, response.getCode());
                    }
                }, error -> LOG.warn("Writing device {}'s flag set failed: {}", endpoint, error.toString()));
    }

    /**
     * One device's reports not yet accepted, and whether a check-in still needs a call. Only
     * one drain runs at a time for a device, so its calls are made in order, one at a time.
     */
    private final class Device {
        private final String endpoint;
        private final Deque<byte[]> reports = new ArrayDeque<>();
        private boolean checkInDue;
        private boolean draining;

        Device(String endpoint) {
            this.endpoint = endpoint;
        }

        synchronized Device dueCheckIn() {
            checkInDue = true;
            return this;
        }

        synchronized Device add(byte[] report) {
            reports.addLast(report);
            return this;
        }

        void start() {
            synchronized (this) {
                if (draining || stopped) {
                    return;
                }
                draining = true;
            }
            try {
                executor.execute(this::drain);
            } catch (RejectedExecutionException e) {
                synchronized (this) {
                    draining = false;
                }
                LOG.error("The executor refused the calls to IoF for device {}, so they wait for its next "
                        + "check-in: {}", endpoint, e.toString());
            }
        }

        /** True when nothing is kept, due or running, so the device can be forgotten. */
        synchronized boolean idle() {
            return reports.isEmpty() && !checkInDue && !draining;
        }

        /**
         * Calls IoF until nothing is due or a call fails. A call with a report also counts as
         * the check-in. Only the latest answer's flag set is delivered, once, at the end.
         */
        private void drain() {
            // draining is cleared in the same lock as the check that nothing is due, so a report
            // added after that check starts a drain of its own. The finally clears it only when
            // the loop is left by an exception, which would otherwise stop the device for good.
            boolean released = false;
            try {
                byte[] flagSet = callIof();
                released = true;
                if (flagSet != null) {
                    deliver(endpoint, flagSet);
                }
            } finally {
                if (!released) {
                    synchronized (this) {
                        draining = false;
                    }
                }
            }
        }

        /** Makes the calls a drain is for, and returns the latest flag set IoF answered, if any. */
        private byte[] callIof() {
            byte[] flagSet = null;
            while (true) {
                byte[] report;
                synchronized (this) {
                    if (stopped || (reports.isEmpty() && !checkInDue)) {
                        draining = false;
                        return flagSet;
                    }
                    report = reports.peekFirst();
                    checkInDue = false;
                }
                IofClient.Outcome outcome;
                IofClient.Answer answer;
                try {
                    answer = iof.checkIn(endpoint, report);
                    outcome = answer.outcome();
                } catch (RuntimeException e) {
                    LOG.error("Check-in for device {} failed, so its report is kept for the next check-in",
                            endpoint, e);
                    answer = null;
                    outcome = IofClient.Outcome.FAILED;
                }
                if (outcome == IofClient.Outcome.ACCEPTED || outcome == IofClient.Outcome.DROPPED) {
                    synchronized (this) {
                        if (report != null) {
                            reports.removeFirst();
                        }
                    }
                    if (outcome == IofClient.Outcome.ACCEPTED) {
                        flagSet = answer.flagSet();
                    }
                    continue;
                }
                if (outcome == IofClient.Outcome.REFUSED) {
                    stopped = true;
                }
                // Kept for the next check-in or report, which starts a new drain.
                synchronized (this) {
                    draining = false;
                }
                return flagSet;
            }
        }
    }

    private final class Registrations implements RegistrationListener {
        @Override
        public void registered(Registration registration, Registration previous,
                Collection<Observation> previousObservations) {
            observeReport(registration);
            checkIn(registration);
        }

        @Override
        public void updated(RegistrationUpdate update, Registration registration, Registration previous) {
            checkIn(registration);
        }

        @Override
        public void unregistered(Registration registration, Collection<Observation> observations,
                boolean expired, Registration newRegistration) {
            // Reports not yet accepted are kept; the device's next check-in sends them. A
            // device with nothing kept is forgotten, so devices that leave hold no memory.
            devices.computeIfPresent(registration.getEndpoint(),
                    (endpoint, device) -> device.idle() ? null : device);
        }
    }

    private final class Notifications implements ObservationListener {
        @Override
        public void newObservation(Observation observation, Registration registration) {
        }

        @Override
        public void cancelled(Observation observation) {
        }

        @Override
        public void onResponse(SingleObservation observation, Registration registration, ObserveResponse response) {
            if (reportPath.equals(observation.getPath()) && response.isSuccess()) {
                received(registration, response.getContent());
            }
        }

        @Override
        public void onResponse(CompositeObservation observation, Registration registration,
                ObserveCompositeResponse response) {
        }

        @Override
        public void onError(Observation observation, Registration registration, Exception error) {
            if (observation instanceof SingleObservation
                    && reportPath.equals(((SingleObservation) observation).getPath())) {
                LOG.warn("Notification of device {}'s report failed: {}", registration.getEndpoint(),
                        error.toString());
            }
        }
    }

    private final class Sends implements SendListener {
        @Override
        public void dataReceived(Registration registration, TimestampedLwM2mNodes data, SendRequest request) {
            // Leshan lists the timestamps oldest first, with a value that has none last, as the
            // newest; reports go to IoF in that order.
            for (Instant timestamp : data.getTimestamps()) {
                received(registration, data.getNodesAt(timestamp).get(reportPath));
            }
        }

        @Override
        public void onError(Registration registration, String errorMessage, Exception error) {
            LOG.warn("A Send from device {} failed: {}", registration.getEndpoint(), errorMessage);
        }
    }
}
