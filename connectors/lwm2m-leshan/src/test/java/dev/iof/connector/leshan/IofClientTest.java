package dev.iof.connector.leshan;

import static org.junit.jupiter.api.Assertions.assertArrayEquals;
import static org.junit.jupiter.api.Assertions.assertEquals;
import static org.junit.jupiter.api.Assertions.assertNull;
import static org.junit.jupiter.api.Assertions.assertThrows;
import static org.junit.jupiter.api.Assertions.assertTrue;

import dev.iof.connector.leshan.IofClient.Answer;
import dev.iof.connector.leshan.IofClient.Outcome;
import java.net.ServerSocket;
import java.net.URI;
import java.nio.charset.StandardCharsets;
import java.time.Duration;
import java.util.ArrayList;
import java.util.LinkedHashMap;
import java.util.List;
import java.util.Map;
import java.util.stream.Collectors;
import org.junit.jupiter.api.AfterEach;
import org.junit.jupiter.api.BeforeEach;
import org.junit.jupiter.api.Test;

/** The check-in call against an IoF that answers over HTTP. */
class IofClientTest {

    private FakeIof iof;

    @BeforeEach
    void start() throws Exception {
        iof = new FakeIof();
    }

    @AfterEach
    void stop() {
        iof.close();
    }

    private IofClient client(int attempts) {
        return new IofClient(iof.url(), "key", Duration.ofSeconds(5), attempts, Duration.ZERO);
    }

    @Test
    void aFailureThatCanPassIsTriedAgainUntilIofAnswers() {
        iof.answer(503, "");
        iof.answer(429, "");
        iof.answer(200, "{\"flag_set\":\"AQI=\"}");

        Answer answer = client(3).checkIn("device-1", null);

        assertEquals(Outcome.ACCEPTED, answer.outcome());
        assertArrayEquals(new byte[] {1, 2}, answer.flagSet());
        assertEquals(3, iof.calls().size());
    }

    @Test
    void after503WithRetryAfterTheNextAttemptWaitsAtLeastThatLong() {
        iof.answer(503, "", "1");
        iof.answer(200, "{}");

        long started = System.nanoTime();
        Answer answer = client(2).checkIn("device-1", null);

        assertEquals(Outcome.ACCEPTED, answer.outcome());
        assertEquals(2, iof.calls().size());
        assertTrue(Duration.ofNanos(System.nanoTime() - started).compareTo(Duration.ofSeconds(1)) >= 0);
    }

    @Test
    void retryAfterIsReadOnlyAsWholeSeconds() {
        assertEquals(Duration.ofSeconds(3), IofClient.retryAfter(" 3 "));
        assertEquals(Duration.ZERO, IofClient.retryAfter("Wed, 21 Oct 2026 07:28:00 GMT"));
        assertEquals(Duration.ZERO, IofClient.retryAfter("-1"));
        assertEquals(Duration.ZERO, IofClient.retryAfter(null));
    }

    @Test
    void aFailureThatLastsEveryAttemptFails() {
        iof.answer(500, "");
        iof.answer(502, "");

        assertEquals(Outcome.FAILED, client(2).checkIn("device-1", null).outcome());
        assertEquals(2, iof.calls().size());
    }

    @Test
    void noAnswerFails() throws Exception {
        int closed;
        try (ServerSocket socket = new ServerSocket(0)) {
            closed = socket.getLocalPort();
        }
        IofClient client = new IofClient(URI.create("http://127.0.0.1:" + closed), "key", Duration.ofSeconds(5),
                2, Duration.ZERO);

        assertEquals(Outcome.FAILED, client.checkIn("device-1", null).outcome());
    }

    @Test
    void aDeviceIdADotSegmentCouldRerouteIsRefusedWithoutACall() {
        for (String id : new String[] {"", ".", ".."}) {
            assertThrows(IllegalArgumentException.class, () -> client(1).checkIn(id, null), id);
        }
        assertEquals(0, iof.calls().size());
    }

    @Test
    void aDeviceIdWithDotsThatIsNotADotSegmentIsSent() throws Exception {
        assertEquals(Outcome.ACCEPTED, client(1).checkIn("...", null).outcome());
        assertEquals("/connector/v1/devices/.../check-ins", iof.nextCall().path);
    }

    @Test
    void anAnswerTheDesignDoesNotListFailsWithoutRetrying() {
        iof.answer(404, "");

        assertEquals(Outcome.FAILED, client(3).checkIn("device-1", null).outcome());
        assertEquals(1, iof.calls().size());
    }

    @Test
    void a200WithoutAFlagSetIsAccepted() {
        Answer answer = client(1).checkIn("device-1", new byte[] {7});

        assertEquals(Outcome.ACCEPTED, answer.outcome());
        assertNull(answer.flagSet());
        assertEquals("{\"report\":\"Bw==\"}", iof.calls().get(0).body);
    }

    @Test
    void a200ThatIsNotACheckInAnswerFailsSoTheReportIsKept() {
        iof.answer(200, "not json");
        iof.answer(200, "{\"flag_set\":7}");
        iof.answer(200, "{\"flag_set\":\"not base64!\"}");
        IofClient client = client(1);

        assertEquals(Outcome.FAILED, client.checkIn("device-1", null).outcome());
        assertEquals(Outcome.FAILED, client.checkIn("device-1", null).outcome());
        assertEquals(Outcome.FAILED, client.checkIn("device-1", null).outcome());
    }

    @Test
    void a400Drops() {
        iof.answer(400, "{\"error\":\"malformed\"}");

        assertEquals(Outcome.DROPPED, client(3).checkIn("device-1", new byte[] {7}).outcome());
        assertEquals(1, iof.calls().size());
    }

    @Test
    void a401Or403RefusesWithoutRetrying() {
        iof.answer(401, "");
        iof.answer(403, "");

        assertEquals(Outcome.REFUSED, client(3).checkIn("device-1", null).outcome());
        assertEquals(Outcome.REFUSED, client(3).checkIn("device-1", null).outcome());
        assertEquals(2, iof.calls().size());
    }

    @Test
    void aBaseUrlWithATrailingSlashGivesTheSamePath() throws Exception {
        IofClient client = new IofClient(URI.create(iof.url() + "/"), "key", Duration.ofSeconds(5), 1,
                Duration.ZERO);

        client.checkIn("ü", null);

        assertEquals("/connector/v1/devices/%C3%BC/check-ins", iof.nextCall().path);
    }

    @Test
    void attemptsMustBeAtLeastOne() {
        assertThrows(IllegalArgumentException.class,
                () -> new IofClient(iof.url(), "key", Duration.ofSeconds(5), 0, Duration.ZERO));
    }

    private IofClient client(int attempts, DeviceFields fields) {
        return new IofClient(iof.url(), "key", Duration.ofSeconds(5), attempts, Duration.ZERO, fields);
    }

    @Test
    void withoutTheIntegratorsFieldsTheCallHasNoFields() {
        assertNull(DeviceFields.NONE.of("device-1"));

        client(1, DeviceFields.NONE).checkIn("device-1", new byte[] {7});
        client(1).checkIn("device-1", null);

        assertEquals("{\"report\":\"Bw==\"}", iof.calls().get(0).body);
        assertEquals("{}", iof.calls().get(1).body);
    }

    @Test
    void theFieldsTheIntegratorReturnsGoWithEachCall() {
        iof.answer(503, "");
        List<String> asked = new ArrayList<>();
        Map<String, String> fields = new LinkedHashMap<>();
        fields.put("tier", "standard");
        fields.put("region", "eu");

        client(2, deviceId -> {
            asked.add(deviceId);
            return fields;
        }).checkIn("device-1", new byte[] {7});

        String body = "{\"report\":\"Bw==\",\"fields\":{\"tier\":\"standard\",\"region\":\"eu\"}}";
        assertEquals(List.of(body, body), iof.calls().stream().map(call -> call.body).collect(Collectors.toList()));
        assertEquals(List.of("device-1", "device-1"), asked);
    }

    @Test
    void emptyFieldsClearThemAndFieldsThatCannotBeFoundOutAreLeftOut() {
        client(1, deviceId -> Map.of()).checkIn("device-1", null);
        client(1, deviceId -> {
            throw new IllegalStateException("the customer database is down");
        }).checkIn("device-1", null);

        assertEquals("{\"fields\":{}}", iof.calls().get(0).body);
        assertEquals("{}", iof.calls().get(1).body);
    }

    @Test
    void aFieldWithNoNameOrNoValueIsLeftOut() {
        Map<String, String> fields = new LinkedHashMap<>();
        fields.put("tier", "standard");
        fields.put("region", null);
        fields.put(null, "eu");

        client(1, deviceId -> fields).checkIn("device-1", null);

        assertEquals("{\"fields\":{\"tier\":\"standard\"}}", iof.calls().get(0).body);
    }

    @Test
    void theReportIsSentUnaltered() {
        byte[] report = "\u0000ÿ report".getBytes(StandardCharsets.ISO_8859_1);

        client(1).checkIn("device-1", report);

        assertEquals("{\"report\":\"AP8gcmVwb3J0\"}", iof.calls().get(0).body);
    }
}
