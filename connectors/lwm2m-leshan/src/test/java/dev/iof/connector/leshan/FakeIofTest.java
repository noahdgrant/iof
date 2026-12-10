package dev.iof.connector.leshan;

import static org.junit.jupiter.api.Assertions.assertArrayEquals;
import static org.junit.jupiter.api.Assertions.assertEquals;
import static org.junit.jupiter.api.Assertions.assertNull;

import dev.iof.connector.leshan.IofClient.Answer;
import dev.iof.connector.leshan.IofClient.Outcome;
import java.time.Duration;
import java.util.concurrent.CompletableFuture;
import java.util.concurrent.TimeUnit;
import org.junit.jupiter.api.AfterEach;
import org.junit.jupiter.api.BeforeEach;
import org.junit.jupiter.api.Test;

/** The fake IoF the connector's tests script. */
class FakeIofTest {

    private FakeIof iof;

    @BeforeEach
    void start() throws Exception {
        iof = new FakeIof();
    }

    @AfterEach
    void stop() {
        iof.close();
    }

    @Test
    void anAnswerScriptedAfterACallIsReadIsForALaterCallNotThatOne() throws Exception {
        IofClient client = new IofClient(iof.url(), "key", Duration.ofSeconds(5), 1, Duration.ZERO);
        iof.hold();
        CompletableFuture<Answer> first = CompletableFuture.supplyAsync(() -> client.checkIn("device-1", null));

        iof.nextCall();
        iof.answer(200, "{\"flag_set\":\"AQI=\"}");
        iof.release();

        Answer answer = first.get(10, TimeUnit.SECONDS);
        assertEquals(Outcome.ACCEPTED, answer.outcome());
        assertNull(answer.flagSet());
        assertArrayEquals(new byte[] {1, 2}, client.checkIn("device-1", null).flagSet());
    }
}
