package dev.iof.connector.leshan;

import com.sun.net.httpserver.HttpServer;
import java.io.IOException;
import java.io.OutputStream;
import java.net.InetAddress;
import java.net.InetSocketAddress;
import java.net.URI;
import java.nio.charset.StandardCharsets;
import java.util.List;
import java.util.concurrent.BlockingQueue;
import java.util.concurrent.CountDownLatch;
import java.util.concurrent.CopyOnWriteArrayList;
import java.util.concurrent.LinkedBlockingQueue;
import java.util.concurrent.TimeUnit;

/**
 * An IoF server's check-in call over real HTTP. It records every call and answers each with
 * the next scripted answer, or 200 {} when none is left.
 */
final class FakeIof implements AutoCloseable {

    /** One call as IoF saw it. */
    static final class Call {
        final String path;
        final String authorization;
        final String body;

        Call(String path, String authorization, String body) {
            this.path = path;
            this.authorization = authorization;
            this.body = body;
        }

        @Override
        public String toString() {
            return path + " " + body;
        }
    }

    private static final class Answer {
        final int status;
        final String body;
        final String retryAfter;

        Answer(int status, String body, String retryAfter) {
            this.status = status;
            this.body = body;
            this.retryAfter = retryAfter;
        }
    }

    private final HttpServer server;
    private final BlockingQueue<Answer> answers = new LinkedBlockingQueue<>();
    private final BlockingQueue<Call> unread = new LinkedBlockingQueue<>();
    private final List<Call> calls = new CopyOnWriteArrayList<>();
    private volatile CountDownLatch held = new CountDownLatch(0);

    FakeIof() throws IOException {
        server = HttpServer.create(new InetSocketAddress(InetAddress.getLoopbackAddress(), 0), 0);
        server.createContext("/", exchange -> {
            String body = new String(exchange.getRequestBody().readAllBytes(), StandardCharsets.UTF_8);
            Call call = new Call(exchange.getRequestURI().getRawPath(),
                    exchange.getRequestHeaders().getFirst("Authorization"), body);
            // The answer is taken before the call can be read, so a test that has read a call
            // and then scripts an answer scripts it for a later call, never for this one.
            Answer answer = answers.poll();
            if (answer == null) {
                answer = new Answer(200, "{}", null);
            }
            publish(call);
            byte[] bytes = answer.body.getBytes(StandardCharsets.UTF_8);
            exchange.getResponseHeaders().set("Content-Type", "application/json");
            // A fresh connection per call: a reused keep-alive connection the server is closing
            // makes a call fail with no answer, which spends an attempt the test did not script.
            exchange.getResponseHeaders().set("Connection", "close");
            if (answer.retryAfter != null) {
                exchange.getResponseHeaders().set("Retry-After", answer.retryAfter);
            }
            exchange.sendResponseHeaders(answer.status, bytes.length == 0 ? -1 : bytes.length);
            try (OutputStream out = exchange.getResponseBody()) {
                out.write(bytes);
            }
        });
        server.start();
    }

    /**
     * Makes a call readable, then waits while {@link #hold} holds it, so anything the handler
     * does after a call is readable happens with the widest gap a test could ever leave.
     */
    private void publish(Call call) {
        calls.add(call);
        unread.add(call);
        try {
            held.await();
        } catch (InterruptedException e) {
            Thread.currentThread().interrupt();
        }
    }

    URI url() {
        return URI.create("http://127.0.0.1:" + server.getAddress().getPort());
    }

    /** Scripts the answer to the next call that has none yet. */
    void answer(int status, String body) {
        answers.add(new Answer(status, body, null));
    }

    /** Scripts the answer to the next call that has none yet, with a {@code Retry-After}. */
    void answer(int status, String body, String retryAfter) {
        answers.add(new Answer(status, body, retryAfter));
    }

    /** Waits for the next call not yet read. */
    Call nextCall() throws InterruptedException {
        Call call = unread.poll(10, TimeUnit.SECONDS);
        if (call == null) {
            throw new AssertionError("IoF got no call; calls so far: " + calls);
        }
        return call;
    }

    /** Holds each call, once it can be read, until {@link #release}. */
    void hold() {
        held = new CountDownLatch(1);
    }

    /** Sends the answers {@link #hold} held back. */
    void release() {
        held.countDown();
    }

    /** Every call so far. */
    List<Call> calls() {
        return List.copyOf(calls);
    }

    @Override
    public void close() {
        server.stop(0);
    }
}
