package dev.iof.connector.phone;

import com.sun.net.httpserver.HttpServer;
import java.io.IOException;
import java.io.OutputStream;
import java.net.InetSocketAddress;
import java.net.URI;
import java.nio.charset.StandardCharsets;
import java.util.ArrayDeque;
import java.util.ArrayList;
import java.util.Base64;
import java.util.Deque;
import java.util.List;
import java.util.concurrent.CountDownLatch;
import java.util.concurrent.ExecutorService;
import java.util.concurrent.Executors;

/** A stub of IoF's check-in call: it answers what a test queued and records each call. */
final class StubIof implements AutoCloseable {

    /** An answer that closes the connection with no status. */
    static final int HANG_UP = -1;
    /** An answer that never comes while the stub is open. */
    static final int STALL = -2;

    static final class Call {
        final String path;
        final String authorization;
        final String body;
        /** The connection it came on, by the client's port. */
        final int port;
        /** When the call arrived, by {@link System#nanoTime}. */
        final long at = System.nanoTime();

        Call(String path, String authorization, String body, int port) {
            this.port = port;
            this.path = path;
            this.authorization = authorization;
            this.body = body;
        }

        @Override
        public String toString() {
            return path + " " + body;
        }
    }

    private final HttpServer server;
    /** A thread per call, so a stalled one does not hold up the next. */
    private final ExecutorService threads = Executors.newCachedThreadPool();
    private final CountDownLatch closed = new CountDownLatch(1);
    private volatile boolean keepsConnections;
    private URI location;
    private final Deque<Object[]> answers = new ArrayDeque<>();
    private final List<Call> calls = new ArrayList<>();

    StubIof() throws IOException {
        server = HttpServer.create(new InetSocketAddress("127.0.0.1", 0), 0);
        server.createContext("/", exchange -> {
            String body = new String(exchange.getRequestBody().readAllBytes(), StandardCharsets.UTF_8);
            Object[] answer;
            synchronized (this) {
                calls.add(new Call(
                        exchange.getRequestURI().getRawPath(),
                        exchange.getRequestHeaders().getFirst("Authorization"),
                        body,
                        exchange.getRemoteAddress().getPort()));
                answer = answers.size() > 1 ? answers.poll() : answers.peek();
                if (location != null) {
                    exchange.getResponseHeaders().set("Location", location + exchange.getRequestURI().getRawPath());
                }
            }
            if ((Integer) answer[0] == STALL) {
                try {
                    closed.await();
                } catch (InterruptedException e) {
                    Thread.currentThread().interrupt();
                }
            }
            if ((Integer) answer[0] < 0) {
                exchange.close();
                return;
            }
            // A client reusing a connection can find the server has dropped it, which fails a
            // call the test queued an answer for.
            if (!keepsConnections) {
                exchange.getResponseHeaders().set("Connection", "close");
            }
            if (answer.length > 2) {
                exchange.getResponseHeaders().set("Retry-After", (String) answer[2]);
            }
            byte[] out = ((String) answer[1]).getBytes(StandardCharsets.UTF_8);
            exchange.sendResponseHeaders((Integer) answer[0], out.length == 0 ? -1 : out.length);
            try (OutputStream stream = exchange.getResponseBody()) {
                stream.write(out);
            }
        });
        server.setExecutor(threads);
        server.start();
    }

    URI url() {
        return URI.create("http://127.0.0.1:" + server.getAddress().getPort());
    }

    /** Leaves each connection open after its answer, as IoF does. */
    StubIof keepingConnections() {
        keepsConnections = true;
        return this;
    }

    /** Queues an answer; the last one queued answers every call after it. */
    synchronized StubIof answer(int status, String body) {
        answers.add(new Object[] {status, body});
        return this;
    }

    /** Queues an answer with a {@code Retry-After}. */
    synchronized StubIof answer(int status, String body, String retryAfter) {
        answers.add(new Object[] {status, body, retryAfter});
        return this;
    }

    /** Queues a redirect to the same path under {@code to}. */
    synchronized StubIof redirect(int status, URI to) {
        location = to;
        return answer(status, "");
    }

    /** Drops what was queued, so the next answer is the only one. */
    synchronized StubIof forget() {
        answers.clear();
        return this;
    }

    StubIof set(int... bytes) {
        byte[] set = new byte[bytes.length];
        for (int i = 0; i < bytes.length; i++) {
            set[i] = (byte) bytes[i];
        }
        return answer(200, "{\"flag_set\":\"" + Base64.getEncoder().encodeToString(set) + "\"}");
    }

    synchronized List<Call> calls() {
        return new ArrayList<>(calls);
    }

    /** The bodies of every call, in order. */
    synchronized List<String> bodies() {
        List<String> bodies = new ArrayList<>();
        for (Call call : calls) {
            bodies.add(call.body);
        }
        return bodies;
    }

    @Override
    public void close() {
        closed.countDown();
        server.stop(0);
        threads.shutdown();
    }
}
