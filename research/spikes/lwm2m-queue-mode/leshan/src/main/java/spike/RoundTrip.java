package spike;

import java.util.ArrayList;
import java.util.List;
import java.util.concurrent.CountDownLatch;
import java.util.concurrent.TimeUnit;
import java.util.concurrent.atomic.AtomicBoolean;
import java.util.concurrent.atomic.AtomicInteger;

import org.eclipse.leshan.core.model.ObjectLoader;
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
import org.eclipse.leshan.server.LeshanServerBuilder;
import org.eclipse.leshan.server.model.VersionedModelProvider;
import org.eclipse.leshan.server.observation.ObservationListener;
import org.eclipse.leshan.server.registration.Registration;
import org.eclipse.leshan.server.registration.RegistrationListener;
import org.eclipse.leshan.server.registration.RegistrationUpdate;
import org.eclipse.leshan.server.send.SendListener;
import org.eclipse.leshan.transport.californium.server.endpoint.CaliforniumServerEndpointsProvider;
import org.eclipse.leshan.transport.californium.server.endpoint.coap.CoapServerProtocolProvider;

/**
 * Spike: write a flag set to a private object on a Queue Mode client and wait
 * for its report, the way the reference connector would.
 *
 * The set is held back until the client's first registration update, so it
 * reaches a client that has already slept once. From then on it is written at
 * every check-in (registration or update) until a report shows the client holds
 * it. On LwM2M 1.0 the report arrives as a notification on resource 1, which
 * is observed after each registration; on 1.1 it arrives by Send.
 *
 * Exits 0 once the expected report arrives, 1 on a wrong report or timeout.
 *
 * Usage: RoundTrip PORT OBJECT_ID FLAG_SET_BYTES TIMEOUT_SECONDS
 */
public final class RoundTrip {

    private static final int FLAG_SET = 0;
    private static final int REPORT = 1;

    public static void main(String[] args) throws Exception {
        int port = Integer.parseInt(args[0]);
        int objectId = Integer.parseInt(args[1]);
        int size = Integer.parseInt(args[2]);
        int timeout = Integer.parseInt(args[3]);

        byte[] flagSet = new byte[size];
        long sum = 0;
        for (int i = 0; i < size; i++) {
            flagSet[i] = (byte) (i * 7);
            sum += flagSet[i] & 0xff;
        }
        String expected = "got " + size + " sum " + sum;

        List<ObjectModel> models = new ArrayList<>(ObjectLoader.loadDefault());
        models.add(new ObjectModel(objectId, "IoF", "Flag set and report", "1.0", false, false,
                new ResourceModel(FLAG_SET, "Flag Set", ResourceModel.Operations.W, false, true,
                        ResourceModel.Type.OPAQUE, "", "", ""),
                new ResourceModel(REPORT, "Report", ResourceModel.Operations.R, false, true,
                        ResourceModel.Type.OPAQUE, "", "", "")));

        LeshanServer server = new LeshanServerBuilder()
                .setObjectModelProvider(new VersionedModelProvider(models))
                .setEndpointsProviders(new CaliforniumServerEndpointsProvider.Builder(new CoapServerProtocolProvider())
                        .addEndpoint("coap://127.0.0.1:" + port).build())
                .build();

        CountDownLatch done = new CountDownLatch(1);
        AtomicBoolean ok = new AtomicBoolean(false);
        AtomicBoolean offering = new AtomicBoolean(false);
        AtomicBoolean held = new AtomicBoolean(false);
        AtomicInteger writes = new AtomicInteger();

        java.util.function.Consumer<byte[]> onReport = bytes -> {
            String got = new String(bytes, java.nio.charset.StandardCharsets.US_ASCII);
            if (got.isEmpty()) {
                log("report resource empty (nothing to report yet)");
                return;
            }
            log("report: " + got);
            held.set(true);
            ok.set(got.equals(expected));
            if (!ok.get()) {
                log("FAIL: expected report: " + expected);
            }
            done.countDown();
        };

        java.util.function.BiConsumer<Registration, String> checkIn = (reg, kind) -> {
            log("check-in (" + kind + ") lwm2m " + reg.getLwM2mVersion() + " queue mode " + reg.usesQueueMode()
                    + " binding " + reg.getBindingMode() + " objects " + reg.getSupportedObject().keySet());
            if (!reg.getSupportedObject().containsKey(objectId)) {
                log("registration does not list /" + objectId + "; ignoring");
                return;
            }
            if (!reg.usesQueueMode()) {
                log("FAIL: client is not in Queue Mode");
                done.countDown();
                return;
            }
            if (!offering.get() || held.get()) {
                return;
            }
            // Leshan would pick TLV, which a Zephyr 1.1 build leaves out (its 1.0
            // option turns TLV on). Opaque (content format 42) works on both versions.
            WriteRequest write = new WriteRequest(ContentFormat.OPAQUE, objectId, 0, FLAG_SET, flagSet);
            int n = writes.incrementAndGet();
            log("write #" + n + " of " + size + " bytes, content format " + write.getContentFormat());
            server.send(reg, write, response -> log("write #" + n + " answered " + response.getCode()),
                    e -> log("write #" + n + " failed: " + e));
        };

        server.getRegistrationService().addListener(new RegistrationListener() {
            @Override
            public void registered(Registration reg, Registration previous, java.util.Collection<Observation> obs) {
                if (reg.getLwM2mVersion().olderThan(org.eclipse.leshan.core.LwM2m.LwM2mVersion.V1_1)
                        && reg.getSupportedObject().containsKey(objectId)) {
                    server.send(reg, new ObserveRequest(objectId, 0, REPORT),
                            r -> log("observe answered " + r.getCode()), e -> log("observe failed: " + e));
                }
                checkIn.accept(reg, "registration");
            }

            @Override
            public void updated(RegistrationUpdate update, Registration reg, Registration previous) {
                if (offering.compareAndSet(false, true)) {
                    log("flag set now available");
                }
                checkIn.accept(reg, "update");
            }

            @Override
            public void unregistered(Registration reg, java.util.Collection<Observation> obs, boolean expired,
                    Registration newReg) {
                log("unregistered, expired " + expired);
            }
        });

        server.getObservationService().addListener(new ObservationListener() {
            @Override
            public void newObservation(Observation observation, Registration reg) {
            }

            @Override
            public void cancelled(Observation observation) {
                log("observation cancelled");
            }

            @Override
            public void onResponse(SingleObservation observation, Registration reg, ObserveResponse response) {
                LwM2mNode node = response.getContent();
                if (node instanceof LwM2mSingleResource r) {
                    log("notify on " + observation.getPath());
                    onReport.accept((byte[]) r.getValue());
                }
            }

            @Override
            public void onResponse(CompositeObservation observation, Registration reg,
                    ObserveCompositeResponse response) {
            }

            @Override
            public void onError(Observation observation, Registration reg, Exception error) {
                log("observation error: " + error);
            }
        });

        server.getSendService().addListener(new SendListener() {
            @Override
            public void dataReceived(Registration reg, TimestampedLwM2mNodes data, SendRequest request) {
                LwM2mNode node = data.getMostRecentNodes().get(new LwM2mPath(objectId, 0, REPORT));
                log("send received, content format " + request.getFormat());
                if (node instanceof LwM2mSingleResource r) {
                    onReport.accept((byte[]) r.getValue());
                }
            }

            @Override
            public void onError(Registration reg, String errorMessage, Exception error) {
                log("send error: " + errorMessage);
            }
        });

        server.start();
        log("listening on coap://127.0.0.1:" + port + ", object " + objectId + ", flag set " + size + " bytes");
        boolean finished = done.await(timeout, TimeUnit.SECONDS);
        // Let the client log its delivery acknowledgement before the server goes away.
        Thread.sleep(1000);
        server.destroy();
        if (!finished) {
            log("FAIL: no report within " + timeout + " s");
        }
        log((finished && ok.get() ? "PASS" : "FAIL") + " after " + writes.get() + " write(s)");
        System.exit(finished && ok.get() ? 0 : 1);
    }

    private static void log(String message) {
        System.out.println("[leshan] " + message);
        System.out.flush();
    }
}
