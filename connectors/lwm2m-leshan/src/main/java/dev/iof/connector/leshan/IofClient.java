package dev.iof.connector.leshan;

import com.fasterxml.jackson.databind.JsonNode;
import com.fasterxml.jackson.databind.ObjectMapper;
import com.fasterxml.jackson.databind.node.ObjectNode;
import java.io.IOException;
import java.net.URI;
import java.net.http.HttpClient;
import java.net.http.HttpRequest;
import java.net.http.HttpResponse;
import java.nio.charset.StandardCharsets;
import java.time.Duration;
import java.util.Base64;
import java.util.LinkedHashMap;
import java.util.Map;
import java.util.Objects;
import org.slf4j.Logger;
import org.slf4j.LoggerFactory;

/**
 * The connector interface's check-in call, {@code POST /connector/v1/devices/{device_id}/check-ins},
 * as the protocol design defines it. A failure that can pass on its own (no answer, 429 or a
 * 5xx) is tried again, waiting twice as long each time, up to the number of attempts given. An
 * answer's {@code Retry-After} makes the wait before the next attempt longer, never shorter.
 */
public final class IofClient {

    private static final Logger LOG = LoggerFactory.getLogger(IofClient.class);
    private static final ObjectMapper JSON = new ObjectMapper();

    /** What IoF's answer tells the connector to do. */
    public enum Outcome {
        /** 200: the report, if any, is recorded. Deliver any flag set. */
        ACCEPTED,
        /** 400: the report can never be applied. Drop it. */
        DROPPED,
        /** 401 or 403: the connector key is refused. Stop and alert the operator. */
        REFUSED,
        /** Anything else: keep the report and try again at the next check-in. */
        FAILED
    }

    /** IoF's answer to one check-in. */
    public static final class Answer {
        private final Outcome outcome;
        private final byte[] flagSet;

        private Answer(Outcome outcome, byte[] flagSet) {
            this.outcome = outcome;
            this.flagSet = flagSet;
        }

        public Outcome outcome() {
            return outcome;
        }

        /** The flag set to deliver, or null when IoF sent none. */
        public byte[] flagSet() {
            return flagSet == null ? null : flagSet.clone();
        }
    }

    private final URI iof;
    private final String connectorKey;
    private final Duration timeout;
    private final int attempts;
    private final Duration firstWait;
    private final DeviceFields fields;
    private final HttpClient http;

    /**
     * A client that sends no device's fields, as {@link DeviceFields#NONE}.
     *
     * @param iof the IoF server's base URL, such as {@code https://iof.example}
     * @param connectorKey the connector key IoF issued
     * @param timeout how long one call may take before it counts as unanswered
     * @param attempts how many times to make a call whose failure can pass, at least 1
     * @param firstWait the wait before the second attempt; each later wait doubles
     */
    public IofClient(URI iof, String connectorKey, Duration timeout, int attempts, Duration firstWait) {
        this(iof, connectorKey, timeout, attempts, firstWait, DeviceFields.NONE);
    }

    /**
     * A client that sends the fields {@code fields} returns for each device, with each call.
     *
     * @param fields what your systems know about each device, as {@link DeviceFields#of} says
     * @see #IofClient(URI, String, Duration, int, Duration) the other values
     */
    public IofClient(URI iof, String connectorKey, Duration timeout, int attempts, Duration firstWait,
            DeviceFields fields) {
        this.fields = Objects.requireNonNull(fields, "fields");
        this.iof = Objects.requireNonNull(iof, "iof");
        this.connectorKey = Objects.requireNonNull(connectorKey, "connectorKey");
        this.timeout = Objects.requireNonNull(timeout, "timeout");
        this.firstWait = Objects.requireNonNull(firstWait, "firstWait");
        if (attempts < 1) {
            throw new IllegalArgumentException("attempts must be at least 1, not " + attempts);
        }
        this.attempts = attempts;
        this.http = HttpClient.newBuilder().connectTimeout(timeout).build();
    }

    /**
     * Makes one check-in for a device.
     *
     * @param deviceId the device ID, the string the firmware gives the agent. It may not be
     *        empty, {@code .} or {@code ..}: a server or proxy on the way would read those as a
     *        path to another route
     * @param report the device's report, passed unaltered, or null for a check-in without one
     * @throws IllegalArgumentException when the device ID is empty, {@code .} or {@code ..}
     */
    public Answer checkIn(String deviceId, byte[] report) {
        if (!isDeviceId(deviceId)) {
            throw new IllegalArgumentException("\"" + deviceId + "\" cannot be a device ID");
        }
        Duration wait = firstWait;
        for (int attempt = 1;; attempt++) {
            HttpRequest request = HttpRequest.newBuilder(checkInUri(deviceId))
                    .timeout(timeout)
                    .header("Authorization", "Bearer " + connectorKey)
                    .header("Content-Type", "application/json")
                    .POST(HttpRequest.BodyPublishers.ofString(body(deviceId, report), StandardCharsets.UTF_8))
                    .build();
            String failure;
            Duration retryAfter = Duration.ZERO;
            try {
                HttpResponse<String> response = http.send(request, HttpResponse.BodyHandlers.ofString());
                int status = response.statusCode();
                if (status != 429 && status < 500) {
                    return answer(deviceId, status, response.body());
                }
                failure = "IoF answered " + status;
                retryAfter = retryAfter(response.headers().firstValue("Retry-After").orElse(null));
            } catch (IOException e) {
                failure = "IoF did not answer: " + e;
            } catch (InterruptedException e) {
                Thread.currentThread().interrupt();
                return new Answer(Outcome.FAILED, null);
            }
            LOG.warn("Check-in for device {}, attempt {} of {}: {}", deviceId, attempt, attempts, failure);
            if (attempt == attempts) {
                return new Answer(Outcome.FAILED, null);
            }
            try {
                // A server that turns a fleet away answers 503 with Retry-After, so calling
                // sooner would only add to what it can't serve.
                Thread.sleep(Math.max(wait.toMillis(), retryAfter.toMillis()));
            } catch (InterruptedException e) {
                Thread.currentThread().interrupt();
                return new Answer(Outcome.FAILED, null);
            }
            wait = wait.multipliedBy(2);
        }
    }

    /**
     * How long a {@code Retry-After} value says to wait, when it is a whole number of seconds,
     * as IoF sends; zero for none, or for an HTTP date, which IoF never sends.
     */
    static Duration retryAfter(String value) {
        if (value == null || !value.strip().matches("[0-9]{1,18}")) {
            return Duration.ZERO;
        }
        return Duration.ofSeconds(Long.parseLong(value.strip()));
    }

    private String body(String deviceId, byte[] report) {
        ObjectNode body = JSON.createObjectNode();
        if (report != null) {
            body.put("report", Base64.getEncoder().encodeToString(report));
        }
        Map<String, String> known = fieldsOf(deviceId);
        if (known != null) {
            ObjectNode values = body.putObject("fields");
            known.forEach(values::put);
        }
        return body.toString();
    }

    /** A copy of the device's fields without null names or values, or {@code null}. */
    private Map<String, String> fieldsOf(String deviceId) {
        try {
            Map<String, String> found = fields.of(deviceId);
            if (found == null) {
                return null;
            }
            Map<String, String> known = new LinkedHashMap<>();
            found.forEach((name, value) -> {
                if (name != null && value != null) {
                    known.put(name, value);
                }
            });
            return known;
        } catch (RuntimeException e) {
            LOG.warn("Check-in for device {}: could not find out its fields, so they are left out: {}",
                    deviceId, e.toString());
            return null;
        }
    }

    private static Answer answer(String deviceId, int status, String body) {
        switch (status) {
            case 200:
                try {
                    JsonNode set = JSON.readTree(body).get("flag_set");
                    if (set == null) {
                        return new Answer(Outcome.ACCEPTED, null);
                    }
                    if (!set.isTextual()) {
                        throw new IOException("flag_set is not a string");
                    }
                    return new Answer(Outcome.ACCEPTED, Base64.getDecoder().decode(set.asText()));
                } catch (IOException | IllegalArgumentException e) {
                    LOG.error("Check-in for device {}: IoF answered 200 with a body that is not a check-in "
                            + "answer, so the report is kept: {}", deviceId, e.getMessage());
                    return new Answer(Outcome.FAILED, null);
                }
            case 400:
                LOG.warn("Check-in for device {}: IoF answered 400, so the report is dropped: {}", deviceId, body);
                return new Answer(Outcome.DROPPED, null);
            case 401:
            case 403:
                LOG.error("IoF refused the connector key ({}), so the connector has stopped: {}", status, body);
                return new Answer(Outcome.REFUSED, null);
            default:
                LOG.error("Check-in for device {}: IoF answered {}, so the report is kept for the next "
                        + "check-in: {}", deviceId, status, body);
                return new Answer(Outcome.FAILED, null);
        }
    }

    /** True when the string can be a device ID in the check-in call's path. */
    static boolean isDeviceId(String deviceId) {
        return !deviceId.isEmpty() && !deviceId.equals(".") && !deviceId.equals("..");
    }

    private URI checkInUri(String deviceId) {
        String base = iof.toString().replaceAll("/+$", "");
        return URI.create(base + "/connector/v1/devices/" + pathSegment(deviceId) + "/check-ins");
    }

    /** Percent-encodes everything but RFC 3986's unreserved characters. */
    private static String pathSegment(String text) {
        StringBuilder out = new StringBuilder();
        for (byte b : text.getBytes(StandardCharsets.UTF_8)) {
            char c = (char) (b & 0xff);
            if ((c >= 'A' && c <= 'Z') || (c >= 'a' && c <= 'z') || (c >= '0' && c <= '9')
                    || c == '-' || c == '.' || c == '_' || c == '~') {
                out.append(c);
            } else {
                out.append('%').append(String.format("%02X", b & 0xff));
            }
        }
        return out.toString();
    }
}
