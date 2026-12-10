package dev.iof.connector.leshan;

import static org.junit.jupiter.api.Assertions.assertArrayEquals;
import static org.junit.jupiter.api.Assertions.assertEquals;
import static org.junit.jupiter.api.Assertions.assertFalse;
import static org.junit.jupiter.api.Assertions.assertTrue;

import dev.iof.connector.leshan.TestDevice.Version;
import java.nio.charset.StandardCharsets;
import java.time.Duration;
import java.time.Instant;
import java.util.ArrayList;
import java.util.Base64;
import java.util.Collection;
import java.util.List;
import java.util.concurrent.BlockingQueue;
import java.util.concurrent.Executor;
import java.util.concurrent.RejectedExecutionException;
import java.util.concurrent.LinkedBlockingQueue;
import java.util.concurrent.TimeUnit;
import java.util.concurrent.atomic.AtomicBoolean;
import org.eclipse.leshan.core.endpoint.Protocol;
import org.eclipse.leshan.core.model.ObjectLoader;
import org.eclipse.leshan.core.model.ObjectModel;
import org.eclipse.leshan.core.observation.CompositeObservation;
import org.eclipse.leshan.core.observation.Observation;
import org.eclipse.leshan.core.observation.SingleObservation;
import org.eclipse.leshan.core.node.TimestampedLwM2mNodes;
import org.eclipse.leshan.core.request.SendRequest;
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
import org.junit.jupiter.api.AfterEach;
import org.junit.jupiter.api.BeforeEach;
import org.junit.jupiter.api.Test;

/**
 * The connector in a real Leshan server, between Leshan clients on LwM2M 1.0 and 1.1 and an
 * IoF that answers over HTTP. The connector calls IoF on the Leshan thread that delivers
 * each event, so once the test's own listener, added after the connector's, hears an event,
 * every call that event causes has been made.
 */
class IofConnectorTest {

    private static final int OBJECT = 32769;
    private static final String KEY = "iof_connector_test";
    // "iof-flag-set" and "iof-report" stand in for the bytes: the connector passes both
    // unaltered and never reads them.
    private static final byte[] FLAG_SET = "iof-flag-set".getBytes(StandardCharsets.US_ASCII);
    private static final String FLAG_SET_BASE64 = "aW9mLWZsYWctc2V0";
    private static final byte[] FLAG_SET_2 = "iof-flag-set-2".getBytes(StandardCharsets.US_ASCII);
    private static final String FLAG_SET_2_BASE64 = "aW9mLWZsYWctc2V0LTI=";
    private static final byte[] REPORT = "iof-report".getBytes(StandardCharsets.US_ASCII);
    private static final String REPORT_BASE64 = "aW9mLXJlcG9ydA==";

    private FakeIof iof;
    private LeshanServer server;
    private final BlockingQueue<String> events = new LinkedBlockingQueue<>();
    private final List<TestDevice> devices = new ArrayList<>();
    private IofConnector connector;
    private IofClient client;
    // A test swaps these to make IoF's calls fail or wait; the connector reads them each call.
    private volatile IofConnector.CheckIn checkIns;
    private volatile Executor executor = Runnable::run;

    @BeforeEach
    void start() throws Exception {
        iof = new FakeIof();
        List<ObjectModel> models = new ArrayList<>(ObjectLoader.loadDefault());
        models.add(IofConnector.objectModel(OBJECT));
        server = new LeshanServerBuilder()
                .setObjectModelProvider(new VersionedModelProvider(models))
                .setEndpointsProviders(new CaliforniumServerEndpointsProvider.Builder()
                        .addEndpoint("coap://127.0.0.1:0").build())
                .build();
        client = new IofClient(iof.url(), KEY, Duration.ofSeconds(5), 1, Duration.ZERO);
        checkIns = client::checkIn;
        connector = IofConnector.attach(server, OBJECT, (id, report) -> checkIns.checkIn(id, report),
                runnable -> executor.execute(runnable));
        server.getRegistrationService().addListener(new RegistrationListener() {
            @Override
            public void registered(Registration reg, Registration previous, Collection<Observation> observations) {
                events.add("registered " + reg.getEndpoint());
            }

            @Override
            public void updated(RegistrationUpdate update, Registration reg, Registration previous) {
                events.add("updated " + reg.getEndpoint());
            }

            @Override
            public void unregistered(Registration reg, Collection<Observation> observations, boolean expired,
                    Registration newReg) {
                events.add("unregistered " + reg.getEndpoint());
            }
        });
        server.getObservationService().addListener(new ObservationListener() {
            @Override
            public void newObservation(Observation observation, Registration reg) {
                events.add("observing " + reg.getEndpoint());
            }

            @Override
            public void cancelled(Observation observation) {
            }

            @Override
            public void onResponse(SingleObservation observation, Registration reg, ObserveResponse response) {
                events.add("notified " + reg.getEndpoint());
            }

            @Override
            public void onResponse(CompositeObservation observation, Registration reg,
                    ObserveCompositeResponse response) {
            }

            @Override
            public void onError(Observation observation, Registration reg, Exception error) {
            }
        });
        server.getSendService().addListener(new SendListener() {
            @Override
            public void dataReceived(Registration reg, TimestampedLwM2mNodes data, SendRequest request) {
                events.add("sent " + reg.getEndpoint());
            }

            @Override
            public void onError(Registration reg, String errorMessage, Exception error) {
            }
        });
        server.start();
    }

    @AfterEach
    void stop() {
        devices.forEach(TestDevice::close);
        server.destroy();
        iof.close();
    }

    private TestDevice device(String endpoint, Version version, int objectId) {
        String uri = server.getEndpoint(Protocol.COAP).getURI().toString();
        TestDevice device = new TestDevice(endpoint, uri, version, objectId);
        devices.add(device);
        return device;
    }

    private void await(String event) throws InterruptedException {
        while (true) {
            String next = events.poll(10, TimeUnit.SECONDS);
            if (next == null) {
                throw new AssertionError("no event: " + event);
            }
            if (next.startsWith(event)) {
                return;
            }
        }
    }

    @Test
    void aFlagSetReachesA11DeviceAndItsSentReportReachesIof() throws Exception {
        iof.answer(200, "{\"flag_set\":\"" + FLAG_SET_BASE64 + "\"}");
        TestDevice device = device("device-1", Version.V1_1, OBJECT);
        device.start();

        FakeIof.Call checkIn = iof.nextCall();
        assertEquals("/connector/v1/devices/device-1/check-ins", checkIn.path);
        assertEquals("Bearer " + KEY, checkIn.authorization);
        assertEquals("{}", checkIn.body);
        assertArrayEquals(FLAG_SET, device.nextFlagSet());

        device.sendReport(REPORT);

        await("sent device-1");
        FakeIof.Call report = iof.nextCall();
        assertEquals("/connector/v1/devices/device-1/check-ins", report.path);
        assertEquals("{\"report\":\"" + REPORT_BASE64 + "\"}", report.body);
    }

    @Test
    void aFlagSetReachesA10DeviceAndItsNotifiedReportReachesIof() throws Exception {
        iof.answer(200, "{\"flag_set\":\"" + FLAG_SET_BASE64 + "\"}");
        TestDevice device = device("device-1", Version.V1_0, OBJECT);
        device.start();

        assertEquals("{}", iof.nextCall().body);
        assertArrayEquals(FLAG_SET, device.nextFlagSet());

        await("observing device-1");
        device.notifyReport(REPORT);
        await("notified device-1");
        assertEquals("{\"report\":\"" + REPORT_BASE64 + "\"}", iof.nextCall().body);
    }

    @Test
    void aFlagSetLargerThanOneBlockIsWrittenWithItsWholeSizeInSize1OnTheFirstBlock() throws Exception {
        // Larger than one CoAP message, so it goes block-wise. Zephyr keeps only the first
        // block of a block-wise write that has no Size1.
        byte[] flagSet = new byte[3000];
        for (int i = 0; i < flagSet.length; i++) {
            flagSet[i] = (byte) i;
        }
        TestDevice device = device("device-1", Version.V1_1, OBJECT);
        device.start();
        assertEquals("{}", iof.nextCall().body);

        iof.answer(200, "{\"flag_set\":\"" + Base64.getEncoder().encodeToString(flagSet) + "\"}");
        device.update();

        assertEquals(3000, device.nextFirstBlockSize1());
        assertArrayEquals(flagSet, device.nextFlagSet());
    }

    @Test
    void aReportPendingWhenA10DeviceRegistersReachesIofWithTheObservation() throws Exception {
        TestDevice device = device("device-1", Version.V1_0, OBJECT);
        device.notifyReport(REPORT);
        device.start();

        // The check-in and the observation's first answer race, so either call may come first.
        List<String> bodies = List.of(iof.nextCall().body, iof.nextCall().body);
        assertTrue(bodies.contains("{\"report\":\"" + REPORT_BASE64 + "\"}"), bodies.toString());
    }

    @Test
    void aRegistrationUpdateIsACheckIn() throws Exception {
        TestDevice device = device("device-1", Version.V1_1, OBJECT);
        device.start();
        await("registered device-1");
        device.update();
        await("updated device-1");

        assertEquals(2, iof.calls().size());
        assertEquals("{}", iof.calls().get(1).body);
    }

    @Test
    void aDeviceThatDoesNotListTheConfiguredObjectIsNotCalledFor() throws Exception {
        TestDevice other = device("other", Version.V1_1, OBJECT + 1);
        other.start();
        await("registered other");
        other.update();
        await("updated other");

        assertEquals(List.of(), iof.calls());
    }

    @Test
    void theDeviceIdIsPercentEncodedInThePath() throws Exception {
        TestDevice device = device("urn:dev/1 a", Version.V1_1, OBJECT);
        device.start();

        assertEquals("/connector/v1/devices/urn%3Adev%2F1%20a/check-ins", iof.nextCall().path);
    }

    @Test
    void aReportIsKeptAfterA5xxAndSentAgainAtTheNextCheckIn() throws Exception {
        TestDevice device = device("device-1", Version.V1_1, OBJECT);
        device.start();
        await("registered device-1");

        iof.answer(503, "");
        device.sendReport(REPORT);
        await("sent device-1");
        iof.answer(200, "{\"flag_set\":\"" + FLAG_SET_BASE64 + "\"}");
        device.update();
        await("updated device-1");
        device.update();
        await("updated device-1");

        List<FakeIof.Call> calls = iof.calls();
        assertEquals(4, calls.size(), calls.toString());
        assertEquals("{\"report\":\"" + REPORT_BASE64 + "\"}", calls.get(1).body);
        assertEquals("{\"report\":\"" + REPORT_BASE64 + "\"}", calls.get(2).body);
        assertEquals("{}", calls.get(3).body);
        assertArrayEquals(FLAG_SET, device.nextFlagSet());
    }

    @Test
    void reportsAreSentInOrderOnceIofAnswers() throws Exception {
        TestDevice device = device("device-1", Version.V1_1, OBJECT);
        device.start();
        await("registered device-1");

        iof.answer(503, "");
        device.sendReport("first".getBytes(StandardCharsets.US_ASCII));
        await("sent device-1");
        iof.answer(429, "");
        device.sendReport("second".getBytes(StandardCharsets.US_ASCII));
        await("sent device-1");
        device.update();
        await("updated device-1");

        List<FakeIof.Call> calls = iof.calls();
        assertEquals(5, calls.size(), calls.toString());
        // The second report waits behind the first, which IoF has not yet accepted.
        assertEquals("{\"report\":\"Zmlyc3Q=\"}", calls.get(1).body);
        assertEquals("{\"report\":\"Zmlyc3Q=\"}", calls.get(2).body);
        assertEquals("{\"report\":\"Zmlyc3Q=\"}", calls.get(3).body);
        assertEquals("{\"report\":\"c2Vjb25k\"}", calls.get(4).body);
    }

    @Test
    void aReportIofAnswers400IsDropped() throws Exception {
        TestDevice device = device("device-1", Version.V1_1, OBJECT);
        device.start();
        await("registered device-1");

        iof.answer(400, "{\"error\":\"the report names another device\"}");
        device.sendReport(REPORT);
        await("sent device-1");
        device.update();
        await("updated device-1");

        List<FakeIof.Call> calls = iof.calls();
        assertEquals(3, calls.size(), calls.toString());
        assertEquals("{}", calls.get(2).body);
    }

    @Test
    void theConnectorStopsWhenIofRefusesItsKey() throws Exception {
        iof.answer(401, "{\"error\":\"unknown key\"}");
        TestDevice device = device("device-1", Version.V1_1, OBJECT);
        device.start();
        await("registered device-1");
        device.sendReport(REPORT);
        await("sent device-1");
        device.update();
        await("updated device-1");

        assertEquals(1, iof.calls().size());
    }

    @Test
    void aRefusalWith403StopsTheConnectorToo() throws Exception {
        iof.answer(403, "{\"error\":\"an operator key\"}");
        TestDevice device = device("device-1", Version.V1_1, OBJECT);
        device.start();
        await("registered device-1");
        device.update();
        await("updated device-1");

        assertEquals(1, iof.calls().size());
        assertTrue(device.noFlagSetWaiting());
    }

    @Test
    void reportsInOneSendReachIofOldestFirst() throws Exception {
        TestDevice device = device("device-1", Version.V1_1, OBJECT);
        device.start();
        await("registered device-1");

        device.sendReports(Instant.ofEpochSecond(1_000), "first".getBytes(StandardCharsets.US_ASCII),
                Instant.ofEpochSecond(2_000), "second".getBytes(StandardCharsets.US_ASCII));
        await("sent device-1");

        List<FakeIof.Call> calls = iof.calls();
        assertEquals(3, calls.size(), calls.toString());
        assertEquals("{\"report\":\"Zmlyc3Q=\"}", calls.get(1).body);
        assertEquals("{\"report\":\"c2Vjb25k\"}", calls.get(2).body);
    }

    @Test
    void onlyTheLatestFlagSetOfOneDrainIsWritten() throws Exception {
        TestDevice device = device("device-1", Version.V1_1, OBJECT);
        device.start();
        await("registered device-1");

        iof.answer(503, "");
        device.sendReport("first".getBytes(StandardCharsets.US_ASCII));
        await("sent device-1");
        iof.answer(503, "");
        device.sendReport("second".getBytes(StandardCharsets.US_ASCII));
        await("sent device-1");
        // The update's drain sends both kept reports, and IoF answers each with a set.
        iof.answer(200, "{\"flag_set\":\"" + FLAG_SET_BASE64 + "\"}");
        iof.answer(200, "{\"flag_set\":\"" + FLAG_SET_2_BASE64 + "\"}");
        device.update();
        await("updated device-1");

        assertEquals(5, iof.calls().size(), iof.calls().toString());
        assertArrayEquals(FLAG_SET_2, device.nextFlagSet());
        assertTrue(device.noFlagSetWaiting());
    }

    @Test
    void aFlagSetForADeviceThatHasLeftWaitsForItsNextCheckIn() throws Exception {
        List<Runnable> held = new ArrayList<>();
        executor = held::add;
        TestDevice device = device("device-1", Version.V1_1, OBJECT);
        device.start();
        await("registered device-1");
        device.stop();
        await("unregistered device-1");

        iof.answer(200, "{\"flag_set\":\"" + FLAG_SET_BASE64 + "\"}");
        executor = Runnable::run;
        held.forEach(Runnable::run);
        assertEquals(1, iof.calls().size());

        iof.answer(200, "{\"flag_set\":\"" + FLAG_SET_BASE64 + "\"}");
        device.start();
        await("registered device-1");
        assertEquals(2, iof.calls().size());
        assertArrayEquals(FLAG_SET, device.nextFlagSet());
        assertTrue(device.noFlagSetWaiting());
    }

    @Test
    void aRefusedObservationLeavesCheckInsWorking() throws Exception {
        TestDevice device = device("device-1", Version.V1_0, OBJECT);
        device.refuseObservation(true);
        device.start();
        assertEquals("{}", iof.nextCall().body);
        device.update();
        assertEquals("{}", iof.nextCall().body);

        // The next registration observes the report again.
        device.refuseObservation(false);
        device.stop();
        await("unregistered device-1");
        device.start();
        assertEquals("{}", iof.nextCall().body);
        await("observing device-1");
        device.notifyReport(REPORT);
        await("notified device-1");
        assertEquals("{\"report\":\"" + REPORT_BASE64 + "\"}", iof.nextCall().body);
    }

    @Test
    void aRejectedExecutionDoesNotStopTheDevice() throws Exception {
        executor = runnable -> {
            throw new RejectedExecutionException("full");
        };
        TestDevice device = device("device-1", Version.V1_1, OBJECT);
        device.start();
        await("registered device-1");
        assertEquals(List.of(), iof.calls());

        executor = Runnable::run;
        device.update();
        await("updated device-1");

        assertEquals(1, iof.calls().size());
    }

    @Test
    void anErrorFromACheckInKeepsTheReportAndDoesNotStopTheDevice() throws Exception {
        TestDevice device = device("device-1", Version.V1_1, OBJECT);
        device.start();
        await("registered device-1");

        AtomicBoolean thrown = new AtomicBoolean();
        checkIns = (id, report) -> {
            if (thrown.compareAndSet(false, true)) {
                throw new IllegalStateException("a bug in the client");
            }
            return client.checkIn(id, report);
        };
        device.sendReport(REPORT);
        await("sent device-1");
        device.update();
        await("updated device-1");

        List<FakeIof.Call> calls = iof.calls();
        assertEquals(2, calls.size(), calls.toString());
        assertEquals("{\"report\":\"" + REPORT_BASE64 + "\"}", calls.get(1).body);
    }

    @Test
    void aDeviceThatHasLeftWithNothingKeptIsForgotten() throws Exception {
        TestDevice device = device("device-1", Version.V1_1, OBJECT);
        device.start();
        await("registered device-1");
        assertTrue(connector.holds("device-1"));

        device.stop();
        await("unregistered device-1");

        assertFalse(connector.holds("device-1"));
    }

    @Test
    void aDeviceThatHasLeftWithAReportKeptIsRemembered() throws Exception {
        TestDevice device = device("device-1", Version.V1_1, OBJECT);
        device.start();
        await("registered device-1");
        iof.answer(503, "");
        device.sendReport(REPORT);
        await("sent device-1");

        device.stop();
        await("unregistered device-1");
        assertTrue(connector.holds("device-1"));

        device.start();
        await("registered device-1");
        List<FakeIof.Call> calls = iof.calls();
        assertEquals(3, calls.size(), calls.toString());
        assertEquals("{\"report\":\"" + REPORT_BASE64 + "\"}", calls.get(2).body);
    }

    @Test
    void aDeviceWhoseEndpointNameIsADotSegmentIsNotServed() throws Exception {
        TestDevice device = device("..", Version.V1_1, OBJECT);
        device.start();
        await("registered ..");
        device.sendReport(REPORT);
        await("sent ..");

        assertEquals(List.of(), iof.calls());
        assertFalse(connector.holds(".."));
    }

    @Test
    void aReportHeldWhenIofRefusesTheKeyReachesIofAfterResume() throws Exception {
        iof.answer(401, "{\"error\":\"unknown key\"}");
        TestDevice device = device("device-1", Version.V1_1, OBJECT);
        device.start();
        await("registered device-1");
        device.sendReport(REPORT);
        await("sent device-1");
        assertEquals(1, iof.calls().size());

        connector.resume(new IofClient(iof.url(), "iof_connector_new", Duration.ofSeconds(5), 1, Duration.ZERO));

        List<FakeIof.Call> calls = iof.calls();
        assertEquals(2, calls.size(), calls.toString());
        assertEquals("Bearer iof_connector_new", calls.get(1).authorization);
        assertEquals("{\"report\":\"" + REPORT_BASE64 + "\"}", calls.get(1).body);
    }
}
