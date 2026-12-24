package dev.iof.connector.phone;

import static org.junit.jupiter.api.Assertions.assertArrayEquals;
import static org.junit.jupiter.api.Assertions.assertEquals;
import static org.junit.jupiter.api.Assertions.assertNotNull;
import static org.junit.jupiter.api.Assertions.assertNull;
import static org.junit.jupiter.api.Assertions.assertThrows;
import static org.junit.jupiter.api.Assertions.assertTrue;

import java.io.IOException;
import java.net.ServerSocket;
import java.net.URI;
import java.nio.charset.StandardCharsets;
import java.nio.file.Files;
import java.nio.file.Path;
import java.time.Clock;
import java.time.Duration;
import java.time.Instant;
import java.time.ZoneId;
import java.time.ZoneOffset;
import java.util.List;
import java.util.stream.Collectors;
import java.util.stream.Stream;
import org.json.JSONObject;
import org.junit.jupiter.api.AfterEach;
import org.junit.jupiter.api.BeforeEach;
import org.junit.jupiter.api.Test;
import org.junit.jupiter.api.Timeout;
import org.junit.jupiter.api.io.TempDir;

/** The phone's gateway against an emulated GATT peer and a stub of IoF's check-in call. */
class PhoneGatewayTest {

    private static final int DELIVERED = 1;
    private static final int REFUSED = 2;
    private static final int CONTACT = 3;

    private static final byte[] REPORT = {10, 11, 12};
    /** REPORT in a check-in call's body. */
    private static final String REPORT_BODY = "{\"report\":\"CgsM\"}";

    @TempDir
    Path store;

    @TempDir
    Path otherPhone;

    private StubIof iof;
    private URI offline;
    private final TestClock clock = new TestClock();

    static final class TestClock extends Clock {
        private volatile Instant now = Instant.parse("2026-01-01T00:00:00Z");

        void advance(Duration by) {
            now = now.plus(by);
        }

        @Override
        public Instant instant() {
            return now;
        }

        @Override
        public ZoneId getZone() {
            return ZoneOffset.UTC;
        }

        @Override
        public Clock withZone(ZoneId zone) {
            return this;
        }
    }

    @BeforeEach
    void start() throws IOException {
        iof = new StubIof();
        // A port nothing listens on: the phone has no way to IoF.
        try (ServerSocket socket = new ServerSocket(0)) {
            offline = URI.create("http://127.0.0.1:" + socket.getLocalPort());
        }
    }

    @AfterEach
    void stop() {
        iof.close();
    }

    private Settings.Builder settings(URI url) {
        return Settings.builder()
                .iofUrl(url)
                .connectorKey("iof_connector_secret")
                .attempts(1)
                .retry(Duration.ZERO)
                .timeout(Duration.ofSeconds(5))
                .linger(Duration.ofMillis(50))
                .maxReportBytes(1000)
                .holdAnswers(Duration.ofHours(1));
    }

    private PhoneGateway gateway(URI url) throws IOException {
        return new PhoneGateway(settings(url).build(), store, clock);
    }

    private PhoneGateway online() throws IOException {
        return gateway(iof.url());
    }

    private PhoneGateway offline() throws IOException {
        return gateway(offline);
    }

    private static byte[] next(EmulatedDevice device) throws InterruptedException {
        return device.nextSet(Duration.ZERO);
    }

    @Test
    void aCheckInWithNothingToReportBringsTheFlagSetAcrossChunks() throws Exception {
        int[] set = new int[50];
        byte[] expected = new byte[50];
        for (int i = 0; i < 50; i++) {
            set[i] = i;
            expected[i] = (byte) i;
        }
        iof.set(set);
        EmulatedDevice device = new EmulatedDevice("dev-1");

        online().contact(device.connect());

        assertArrayEquals(expected, next(device));
        assertEquals(List.of(), device.controls());
        assertEquals("/connector/v1/devices/dev-1/check-ins", iof.calls().get(0).path);
        assertEquals("Bearer iof_connector_secret", iof.calls().get(0).authorization);
        assertEquals(List.of("{}"), iof.bodies());
    }

    @Test
    void aReportReachesIofUnalteredAndTheDeviceIsToldItWasDeliveredBeforeItGetsTheSet()
            throws Exception {
        iof.set(7);
        EmulatedDevice device = new EmulatedDevice("dev-1");
        device.report(REPORT);

        online().contact(device.connect());

        assertEquals(List.of(REPORT_BODY), iof.bodies());
        assertEquals(List.of(DELIVERED), device.controls());
        assertArrayEquals(new byte[] {7}, next(device));
        assertNull(device.pendingReport());
    }

    @Test
    void withoutTheAppsFieldsTheCallHasNoFields() throws Exception {
        assertNull(DeviceFields.NONE.of("dev-1"));
        iof.set(7);
        EmulatedDevice device = new EmulatedDevice("dev-1");
        device.report(REPORT);

        new PhoneGateway(settings(iof.url()).deviceFields(DeviceFields.NONE).build(), store, clock)
                .contact(device.connect());

        assertEquals(List.of(REPORT_BODY), iof.bodies());
    }

    @Test
    void theFieldsTheAppReturnsGoWithEachCall() throws Exception {
        iof.answer(503, "");
        iof.set(7);
        List<String> asked = new java.util.ArrayList<>();
        DeviceFields fields = deviceId -> {
            asked.add(deviceId);
            return java.util.Collections.singletonMap("site", "north");
        };
        EmulatedDevice device = new EmulatedDevice("dev-1");
        device.report(REPORT);

        new PhoneGateway(settings(iof.url()).attempts(2).deviceFields(fields).build(), store, clock)
                .contact(device.connect());

        // The order of a JSON object's members is not fixed, so the bodies are compared as JSON.
        Object body = new JSONObject("{\"report\":\"CgsM\",\"fields\":{\"site\":\"north\"}}").toMap();
        assertEquals(List.of(body, body),
                iof.bodies().stream().map(sent -> new JSONObject(sent).toMap()).collect(Collectors.toList()));
        assertEquals(List.of("dev-1", "dev-1"), asked);
        assertArrayEquals(new byte[] {7}, next(device));
    }

    @Test
    void emptyFieldsClearThemAndFieldsThatCannotBeFoundOutAreLeftOut() throws Exception {
        iof.answer(200, "{}");
        DeviceFields failing = deviceId -> {
            throw new IllegalStateException("no network to the customer database");
        };

        new PhoneGateway(settings(iof.url()).deviceFields(deviceId -> java.util.Collections.emptyMap()).build(),
                store, clock).contact(new EmulatedDevice("dev-1").connect());
        new PhoneGateway(settings(iof.url()).deviceFields(failing).build(), otherPhone, clock)
                .contact(new EmulatedDevice("dev-2").connect());

        assertEquals(List.of("{\"fields\":{}}", "{}"), iof.bodies());
    }

    @Test
    void aFieldWithNoNameOrNoValueIsLeftOut() throws Exception {
        iof.answer(200, "{}");
        java.util.Map<String, String> fields = new java.util.HashMap<>();
        fields.put("site", "north");
        fields.put("tier", null);
        fields.put(null, "eu");

        new PhoneGateway(settings(iof.url()).deviceFields(deviceId -> fields).build(), store, clock)
                .contact(new EmulatedDevice("dev-1").connect());

        assertEquals(List.of("{\"fields\":{\"site\":\"north\"}}"), iof.bodies());
    }

    @Test
    void nothingToDeliverIsContactForACheckInAndDeliveredForAReport() throws Exception {
        iof.answer(200, "{}");
        EmulatedDevice silent = new EmulatedDevice("dev-1");
        EmulatedDevice reporting = new EmulatedDevice("dev-2");
        reporting.report(REPORT);
        PhoneGateway gateway = online();

        gateway.contact(silent.connect());
        gateway.contact(reporting.connect());

        assertEquals(List.of(CONTACT), silent.controls());
        assertEquals(List.of(DELIVERED), reporting.controls());
        assertNull(next(silent));
        assertNull(next(reporting));
    }

    @Test
    void aReportIofRefusesReachesTheDeviceAsRefusedAndIsNotSentAgain() throws Exception {
        iof.answer(400, "{\"error\":\"malformed\"}");
        EmulatedDevice device = new EmulatedDevice("dev-1");
        device.report(REPORT);
        PhoneGateway gateway = online();

        gateway.contact(device.connect());

        assertEquals(List.of(REFUSED), device.controls());
        assertEquals(0, gateway.sync());
        assertEquals(1, iof.calls().size());
    }

    @Test
    void aReportIsHeldUntilThePhoneCanReachIofAndTheSetUntilTheDeviceIsInRange()
            throws Exception {
        EmulatedDevice device = new EmulatedDevice("dev-1");
        device.report(REPORT);

        offline().contact(device.connect());

        // Out of reach of IoF: nothing is claimed to the device, which keeps its report.
        assertEquals(List.of(), device.controls());
        assertArrayEquals(REPORT, device.pendingReport());

        // Later, and after the app restarted, the phone has a network and no device.
        iof.set(7);
        assertEquals(0, online().sync());
        assertEquals(List.of(REPORT_BODY), iof.bodies());

        // Later still, the phone is back at the device, without a network.
        offline().contact(device.connect());

        assertEquals(List.of(DELIVERED), device.controls());
        assertArrayEquals(new byte[] {7}, next(device));
        assertNull(device.pendingReport());

        // That contact's check-in is still to be made, without the report IoF has.
        assertEquals(0, online().sync());
        assertEquals(List.of(REPORT_BODY, "{}"), iof.bodies());
    }

    @Test
    void whatWasHandedOverIsNotHandedOverAgain() throws Exception {
        EmulatedDevice device = new EmulatedDevice("dev-1");
        offline().contact(device.connect());
        iof.set(7);
        online().sync();
        offline().contact(device.connect());
        assertArrayEquals(new byte[] {7}, next(device));

        offline().contact(device.connect());

        assertNull(next(device));
        assertEquals(List.of(), device.controls());
    }

    @Test
    void aCheckInWithNothingToReportMadeOutOfReachOfIofIsMadeAtSync() throws Exception {
        offline().contact(new EmulatedDevice("dev-1").connect());
        iof.set(7);

        assertEquals(0, online().sync());
        assertEquals(0, online().sync());

        assertEquals(List.of("{}"), iof.bodies());
    }

    @Test
    void aSyncThatCannotReachIofKeepsWhatIsHeld() throws Exception {
        EmulatedDevice device = new EmulatedDevice("dev-1");
        device.report(REPORT);
        offline().contact(device.connect());

        assertEquals(1, offline().sync());
        iof.answer(503, "");
        assertEquals(1, online().sync());

        iof.forget().answer(200, "{}");
        assertEquals(0, online().sync());
        assertEquals(List.of(REPORT_BODY, REPORT_BODY), iof.bodies());
    }

    @Test
    void aSyncStopsAtTheFirstCallThatCannotReachIof() throws Exception {
        offline().contact(new EmulatedDevice("dev-1").connect());
        offline().contact(new EmulatedDevice("dev-2").connect());
        iof.answer(503, "");

        assertEquals(2, online().sync());

        assertEquals(1, iof.calls().size());
    }

    @Test
    void ofOneDevicesReportsOnlyTheNewestIsHeld() throws Exception {
        EmulatedDevice device = new EmulatedDevice("dev-1");
        device.report(new byte[] {1});
        offline().contact(device.connect());
        device.report(REPORT);
        offline().contact(device.connect());
        iof.answer(200, "{}");

        online().sync();

        assertEquals(List.of(REPORT_BODY), iof.bodies());
    }

    @Test
    void aHeldReportIsDroppedWhenTheDeviceHasNoneBecauseAnotherGatewayDeliveredIt()
            throws Exception {
        EmulatedDevice device = new EmulatedDevice("dev-1");
        device.report(new byte[] {1});
        offline().contact(device.connect());
        iof.answer(200, "{}");
        device.report(REPORT);
        new PhoneGateway(settings(iof.url()).build(), otherPhone, clock).contact(device.connect());

        online().contact(device.connect());

        assertEquals(List.of(REPORT_BODY, "{}"), iof.bodies());
    }

    @Test
    void aDeviceIsNotToldDeliveredForAReportIofHasNotTaken() throws Exception {
        EmulatedDevice device = new EmulatedDevice("dev-1");
        device.report(new byte[] {1});
        offline().contact(device.connect());
        iof.set(7);
        online().sync();
        // The device's report has changed since.
        device.report(REPORT);

        offline().contact(device.connect());

        assertEquals(List.of(), device.controls());
        assertArrayEquals(new byte[] {7}, next(device));
        assertArrayEquals(REPORT, device.pendingReport());
        online().sync();
        assertEquals(List.of("{\"report\":\"AQ==\"}", REPORT_BODY), iof.bodies());
    }

    @Test
    void aRefusalAnsweredAtSyncReachesTheDeviceAtItsNextContact() throws Exception {
        EmulatedDevice device = new EmulatedDevice("dev-1");
        device.report(REPORT);
        offline().contact(device.connect());
        iof.answer(400, "{\"error\":\"malformed\"}");
        assertEquals(0, online().sync());

        offline().contact(device.connect());

        assertEquals(List.of(REFUSED), device.controls());
    }

    @Test
    void aHeldAnswerOlderThanTheAppAllowsIsDropped() throws Exception {
        EmulatedDevice device = new EmulatedDevice("dev-1");
        device.report(REPORT);
        offline().contact(device.connect());
        iof.set(7);
        online().sync();
        clock.advance(Duration.ofHours(1).plusSeconds(1));

        offline().contact(device.connect());

        assertEquals(List.of(), device.controls());
        assertNull(next(device));
    }

    @Test
    void theAnswerOfACallMadeNowReplacesAHeldOne() throws Exception {
        EmulatedDevice device = new EmulatedDevice("dev-1");
        offline().contact(device.connect());
        iof.set(7);
        online().sync();
        iof.forget().set(8);

        online().contact(device.connect());

        assertArrayEquals(new byte[] {8}, next(device));
        assertNull(next(device));
    }

    @Test
    void aLinkThatDropsWhileTheAnswerIsWrittenLeavesItHeld() throws Exception {
        iof.set(7);
        EmulatedDevice device = new EmulatedDevice("dev-1");
        device.report(REPORT);
        // Delivered goes through, then the link drops before the set does.
        device.dropAfterWrites = 1;
        PhoneGateway gateway = online();

        assertThrows(IOException.class, () -> gateway.contact(device.connect()));
        assertNull(next(device));
        offline().contact(device.connect());

        assertArrayEquals(new byte[] {7}, next(device));
        assertEquals(List.of(DELIVERED), device.controls());
    }

    @Test
    void aReportSentOnTheOpenConnectionIsASecondCheckIn() throws Exception {
        iof.answer(200, "{}").set(7);
        EmulatedDevice device = new EmulatedDevice("dev-1");
        PhoneGateway gateway = new PhoneGateway(
                settings(iof.url()).linger(Duration.ofSeconds(2)).build(), store, clock);
        Thread contact = contactInBackground(gateway, device);
        while (device.controls().isEmpty()) {
            Thread.onSpinWait();
        }

        device.report(REPORT);

        assertArrayEquals(new byte[] {7}, device.nextSet(Duration.ofSeconds(5)));
        assertEquals(List.of("{}", REPORT_BODY), iof.bodies());
        contact.interrupt();
        contact.join();
    }

    @Test
    void aSecondConnectionOfADeviceInContactIsClosedWithNoCall() throws Exception {
        iof.set(7);
        EmulatedDevice device = new EmulatedDevice("dev-1");
        PhoneGateway gateway = new PhoneGateway(
                settings(iof.url()).linger(Duration.ofSeconds(2)).build(), store, clock);
        Thread contact = contactInBackground(gateway, device);
        assertNotNull(device.nextSet(Duration.ofSeconds(5)));
        EmulatedDevice other = new EmulatedDevice("dev-1");
        EmulatedDevice.Link second = other.connect();

        gateway.contact(second);

        assertTrue(second.closed);
        assertEquals(1, iof.calls().size());
        contact.interrupt();
        contact.join();
    }

    private static Thread contactInBackground(PhoneGateway gateway, EmulatedDevice device) {
        EmulatedDevice.Link link = device.connect();
        Thread thread = new Thread(() -> {
            try {
                gateway.contact(link);
            } catch (IOException e) {
                // The test interrupts the linger to end the contact.
            }
        });
        thread.start();
        return thread;
    }

    @Test
    void aStatusThatCanPassIsTriedAgain() throws Exception {
        iof.answer(503, "").answer(429, "").set(7);
        EmulatedDevice device = new EmulatedDevice("dev-1");

        new PhoneGateway(settings(iof.url()).attempts(3).build(), store, clock)
                .contact(device.connect());

        assertArrayEquals(new byte[] {7}, next(device));
        assertEquals(3, iof.calls().size());
    }

    @Test
    void callsOneAfterAnotherUseOneConnection() throws Exception {
        iof.keepingConnections().answer(503, "{\"error\":\"busy\"}").answer(400, "{\"error\":\"malformed\"}").set(7);
        PhoneGateway gateway = new PhoneGateway(settings(iof.url()).attempts(2).build(), store, clock);

        gateway.contact(new EmulatedDevice("dev-1").connect());
        gateway.contact(new EmulatedDevice("dev-2").connect());

        assertEquals(3, iof.calls().size());
        assertEquals(1, iof.calls().stream().map(call -> call.port).distinct().count());
    }

    @Test
    // Without the read timeout the call never returns, and no interrupt ends a socket read.
    @Timeout(value = 60, threadMode = Timeout.ThreadMode.SEPARATE_THREAD)
    void aCallThatGetsNoAnswerIsTriedAgain() throws Exception {
        for (int unanswered : new int[] {StubIof.HANG_UP, StubIof.STALL}) {
            iof.forget().answer(unanswered, "").set(7);
            int before = iof.calls().size();
            EmulatedDevice device = new EmulatedDevice("dev-1");
            Settings settings =
                    settings(iof.url()).attempts(2).timeout(Duration.ofSeconds(2)).build();

            new PhoneGateway(settings, store, clock).contact(device.connect());

            assertArrayEquals(new byte[] {7}, next(device));
            assertEquals(before + 2, iof.calls().size());
        }
    }

    @Test
    void eachWaitToCallAgainIsTwiceTheOneBefore() throws Exception {
        iof.answer(503, "").answer(503, "").set(7);
        Settings settings =
                settings(iof.url()).attempts(3).retry(Duration.ofMillis(200)).build();

        new PhoneGateway(settings, store, clock).contact(new EmulatedDevice("dev-1").connect());

        List<StubIof.Call> calls = iof.calls();
        // Lower bounds only: a slow machine makes a gap longer, never shorter.
        assertTrue(calls.get(1).at - calls.get(0).at >= Duration.ofMillis(200).toNanos());
        assertTrue(calls.get(2).at - calls.get(1).at >= Duration.ofMillis(400).toNanos());
    }

    @Test
    void after503WithRetryAfterTheNextCallWaitsAtLeastThatLong() throws Exception {
        iof.answer(503, "", "1").set(7);
        Settings settings = settings(iof.url()).attempts(2).retry(Duration.ofMillis(1)).build();

        new PhoneGateway(settings, store, clock).contact(new EmulatedDevice("dev-1").connect());

        List<StubIof.Call> calls = iof.calls();
        assertEquals(2, calls.size());
        assertTrue(calls.get(1).at - calls.get(0).at >= Duration.ofSeconds(1).toNanos());
    }

    @Test
    void retryAfterIsReadOnlyAsWholeSeconds() {
        assertEquals(3000, IofClient.retryAfterMillis(" 3 "));
        assertEquals(0, IofClient.retryAfterMillis("Wed, 21 Oct 2026 07:28:00 GMT"));
        assertEquals(0, IofClient.retryAfterMillis("-1"));
        assertEquals(0, IofClient.retryAfterMillis(null));
    }

    @Test
    void aRedirectIsNotFollowedSoTheKeyStaysAtIofsUrl() throws Exception {
        try (StubIof elsewhere = new StubIof()) {
            elsewhere.answer(200, "{}");
            for (int status : new int[] {301, 302, 303, 307, 308}) {
                iof.forget().redirect(status, elsewhere.url());
                PhoneGateway gateway = online();

                gateway.contact(new EmulatedDevice("dev-1").connect());

                assertEquals(0, elsewhere.calls().size(), "status " + status);
                assertTrue(gateway.haltedReason().contains(Integer.toString(status)));
            }
        }
    }

    @Test
    void iofsBaseUrlMayHaveAPathAndTrailingSlashes() throws Exception {
        iof.answer(200, "{}");

        gateway(URI.create(iof.url() + "/fleet/iof//")).contact(new EmulatedDevice("dev-1").connect());

        assertEquals("/fleet/iof/connector/v1/devices/dev-1/check-ins", iof.calls().get(0).path);
    }

    @Test
    void a200ThatIsNotACheckInAnswerNeverTellsTheDeviceItsReportWasDelivered() throws Exception {
        for (String body : new String[] {"not json", "[]", "{\"flag_set\":5}", "{\"flag_set\":\"!\"}"}) {
            iof.forget().answer(200, body);
            EmulatedDevice device = new EmulatedDevice("dev-1");
            device.report(REPORT);
            PhoneGateway gateway = online();

            gateway.contact(device.connect());

            assertEquals(List.of(), device.controls(), body);
            assertEquals(1, gateway.sync(), body);
        }
    }

    @Test
    void aWrongKeyStopsTheGatewayCallingIofAndKeepsWhatIsHeld() throws Exception {
        for (int status : new int[] {401, 403, 404, 302}) {
            iof.forget().answer(status, "{\"error\":\"bad key\"}");
            int before = iof.calls().size();
            EmulatedDevice first = new EmulatedDevice("dev-1");
            first.report(REPORT);
            PhoneGateway gateway = online();
            assertNull(gateway.haltedReason());

            gateway.contact(first.connect());
            gateway.contact(new EmulatedDevice("dev-2").connect());
            assertEquals(2, gateway.sync(), "status " + status);

            assertEquals(before + 1, iof.calls().size(), "status " + status);
            assertTrue(gateway.haltedReason().contains(Integer.toString(status)));
            assertEquals(List.of(), first.controls());
        }
    }

    @Test
    void aReportTooLargeForIofDoesNotStopTheOtherDevices() throws Exception {
        for (int status : new int[] {413, 414}) {
            EmulatedDevice first = new EmulatedDevice("dev-1");
            first.report(REPORT);
            offline().contact(first.connect());
            EmulatedDevice second = new EmulatedDevice("dev-2");
            second.report(REPORT);
            offline().contact(second.connect());
            iof.forget().answer(status, "{}");
            int before = iof.calls().size();
            PhoneGateway gateway = online();

            assertEquals(2, gateway.sync());

            assertEquals(before + 2, iof.calls().size());
            assertNull(gateway.haltedReason());
        }
    }

    @Test
    void aDeviceIdThatCannotBeOneUrlSegmentIsNeverSentToIofNorHeld() throws Exception {
        iof.set(7);
        PhoneGateway gateway = online();
        for (byte[] id : new byte[][] {{}, {'.'}, {'.', '.'}, {(byte) 0xff}}) {
            EmulatedDevice device = new EmulatedDevice(id, 23);
            device.report(REPORT);
            EmulatedDevice.Link link = device.connect();

            gateway.contact(link);

            assertTrue(link.closed);
            assertNull(next(device));
        }
        assertEquals(0, gateway.sync());
        assertEquals(0, iof.calls().size());
        assertEquals(List.of(), files());
    }

    @Test
    void aDeviceIdIsOneUrlSegmentAndNeverAPathOnThePhone() throws Exception {
        EmulatedDevice device = new EmulatedDevice("../a b/é");
        device.report(REPORT);
        offline().contact(device.connect());
        assertEquals(1, files().size());
        assertTrue(files().get(0).matches("[0-9a-f]{64}\\.json"), files().get(0));
        iof.answer(200, "{}");

        online().sync();

        assertEquals("/connector/v1/devices/..%2Fa%20b%2F%C3%A9/check-ins", iof.calls().get(0).path);
    }

    private List<String> files() throws IOException {
        try (Stream<Path> files = Files.list(store)) {
            return files.map(file -> file.getFileName().toString()).collect(Collectors.toList());
        }
    }

    @Test
    void aDamagedFileOfTheStoreIsDroppedAndTheOthersStillSent() throws Exception {
        EmulatedDevice device = new EmulatedDevice("dev-1");
        device.report(REPORT);
        offline().contact(device.connect());
        Files.write(store.resolve("junk.json"), "{".getBytes(StandardCharsets.UTF_8));
        iof.answer(200, "{}");

        assertEquals(0, online().sync());

        assertEquals(List.of(REPORT_BODY), iof.bodies());
        assertEquals(1, files().size());
        assertTrue(!files().contains("junk.json"));
    }

    @Test
    void aReportLongerThanTheAppAllowsIsDroppedAndNeitherSentNorHeld() throws Exception {
        EmulatedDevice device = new EmulatedDevice("dev-1");
        device.report(new byte[1001]);

        online().contact(device.connect());

        assertEquals(0, iof.calls().size());
        assertEquals(List.of(), files());
    }

    @Test
    void aBadChunkIsDroppedWithItsMessage() throws Exception {
        iof.answer(200, "{\"flag_set\":null}");
        EmulatedDevice device = new EmulatedDevice("dev-1");
        // An empty value, a chunk of no message, a started message cut off by an undefined
        // flag bit, and its end.
        device.garbage = List.of(
                new byte[] {}, new byte[] {2, 9}, new byte[] {1, 9}, new byte[] {4, 9}, new byte[] {2, 9});
        device.report(REPORT);

        online().contact(device.connect());

        assertEquals(List.of(REPORT_BODY), iof.bodies());
        assertEquals(List.of(DELIVERED), device.controls());
    }

    @Test
    void anInterruptEndsTheWaitToCallAgain() throws Exception {
        iof.answer(503, "");
        PhoneGateway gateway = new PhoneGateway(
                settings(iof.url()).attempts(3).retry(Duration.ofHours(1)).build(), store, clock);
        EmulatedDevice device = new EmulatedDevice("dev-1");
        Thread contact = contactInBackground(gateway, device);
        while (iof.calls().isEmpty()) {
            Thread.onSpinWait();
        }

        contact.interrupt();
        contact.join();

        assertEquals(1, iof.calls().size());
    }

    @Test
    void everySettingMustBeGivenAndBeOneThatCanWork() {
        assertThrows(IllegalArgumentException.class, () -> Settings.builder().build());
        for (String url : new String[] {
            "ftp://iof.example", "https://iof.example/?a=b", "https://iof.example/#f", "iof.example"
        }) {
            assertThrows(
                    IllegalArgumentException.class,
                    () -> settings(URI.create(url)).build(),
                    url);
        }
        for (String key : new String[] {"", "has space", "café"}) {
            IllegalArgumentException refused = assertThrows(
                    IllegalArgumentException.class,
                    () -> settings(iof.url()).connectorKey(key).build());
            assertTrue(key.isEmpty() || !refused.getMessage().contains(key));
        }
        assertThrows(IllegalArgumentException.class, () -> settings(iof.url()).attempts(0).build());
        assertThrows(
                IllegalArgumentException.class, () -> settings(iof.url()).maxReportBytes(0).build());
        assertThrows(
                IllegalArgumentException.class,
                () -> settings(iof.url()).timeout(Duration.ZERO).build());
        // The platform reads a timeout of no milliseconds as no timeout at all.
        assertThrows(
                IllegalArgumentException.class,
                () -> settings(iof.url()).timeout(Duration.ofNanos(1)).build());
        assertThrows(
                IllegalArgumentException.class,
                () -> settings(iof.url()).linger(Duration.ofMillis(-1)).build());
        assertThrows(
                IllegalArgumentException.class,
                () -> settings(iof.url()).retry(Duration.ofMillis(-1)).build());
        assertThrows(
                IllegalArgumentException.class,
                () -> settings(iof.url()).holdAnswers(Duration.ofMillis(-1)).build());
    }
}
