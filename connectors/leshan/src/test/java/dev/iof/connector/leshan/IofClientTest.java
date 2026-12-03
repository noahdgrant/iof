package dev.iof.connector.leshan;

import static org.junit.jupiter.api.Assertions.assertArrayEquals;
import static org.junit.jupiter.api.Assertions.assertEquals;
import static org.junit.jupiter.api.Assertions.assertNull;
import static org.junit.jupiter.api.Assertions.assertThrows;

import dev.iof.connector.leshan.IofClient.Answer;
import dev.iof.connector.leshan.IofClient.Outcome;
import java.net.ServerSocket;
import java.net.URI;
import java.nio.charset.StandardCharsets;
import java.time.Duration;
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

    @Test
    void theReportIsSentUnaltered() {
        byte[] report = "\u0000ÿ report".getBytes(StandardCharsets.ISO_8859_1);

        client(1).checkIn("device-1", report);

        assertEquals("{\"report\":\"AP8gcmVwb3J0\"}", iof.calls().get(0).body);
    }
}
