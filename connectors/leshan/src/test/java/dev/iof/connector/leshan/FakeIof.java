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

        Answer(int status, String body) {
            this.status = status;
            this.body = body;
        }
    }

    private final HttpServer server;
    private final BlockingQueue<Answer> answers = new LinkedBlockingQueue<>();
    private final BlockingQueue<Call> unread = new LinkedBlockingQueue<>();
    private final List<Call> calls = new CopyOnWriteArrayList<>();

    FakeIof() throws IOException {
        server = HttpServer.create(new InetSocketAddress(InetAddress.getLoopbackAddress(), 0), 0);
        server.createContext("/", exchange -> {
            String body = new String(exchange.getRequestBody().readAllBytes(), StandardCharsets.UTF_8);
            Call call = new Call(exchange.getRequestURI().getRawPath(),
                    exchange.getRequestHeaders().getFirst("Authorization"), body);
            calls.add(call);
            unread.add(call);
            Answer answer = answers.poll();
            if (answer == null) {
                answer = new Answer(200, "{}");
            }
            byte[] bytes = answer.body.getBytes(StandardCharsets.UTF_8);
            exchange.getResponseHeaders().set("Content-Type", "application/json");
            // A fresh connection per call: a reused keep-alive connection the server is closing
            // makes a call fail with no answer, which spends an attempt the test did not script.
            exchange.getResponseHeaders().set("Connection", "close");
            exchange.sendResponseHeaders(answer.status, bytes.length == 0 ? -1 : bytes.length);
            try (OutputStream out = exchange.getResponseBody()) {
                out.write(bytes);
            }
        });
        server.start();
    }

    URI url() {
        return URI.create("http://127.0.0.1:" + server.getAddress().getPort());
    }

    /** Scripts the answer to the next call that has none yet. */
    void answer(int status, String body) {
        answers.add(new Answer(status, body));
    }

    /** Waits for the next call not yet read. */
    Call nextCall() throws InterruptedException {
        Call call = unread.poll(10, TimeUnit.SECONDS);
        if (call == null) {
            throw new AssertionError("IoF got no call; calls so far: " + calls);
        }
        return call;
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
