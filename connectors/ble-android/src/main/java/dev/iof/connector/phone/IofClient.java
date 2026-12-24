package dev.iof.connector.phone;

import java.io.ByteArrayOutputStream;
import java.io.IOException;
import java.io.InputStream;
import java.io.OutputStream;
import java.net.HttpURLConnection;
import java.net.URL;
import java.nio.charset.StandardCharsets;
import java.util.Base64;
import java.util.LinkedHashMap;
import java.util.Map;
import java.util.logging.Logger;
import org.json.JSONException;
import org.json.JSONObject;

/** The check-in call, as "Connector interface" in design/protocol.md defines it. */
final class IofClient {

    private static final Logger LOG = Logger.getLogger(IofClient.class.getName());

    /** What IoF answered. */
    static final class Answer {
        final boolean refused;
        /** The flag set to deliver, exactly as IoF signed it, or {@code null}. */
        final byte[] flagSet;

        private Answer(boolean refused, byte[] flagSet) {
            this.refused = refused;
            this.flagSet = flagSet;
        }
    }

    /** Why a check-in has no answer. */
    static final class NoAnswer extends Exception {
        private static final long serialVersionUID = 1L;

        /** Whether only this device's call failed, so another device's may still work. */
        final boolean thisDeviceOnly;

        private NoAnswer(String why, boolean thisDeviceOnly) {
            super(why);
            this.thisDeviceOnly = thisDeviceOnly;
        }
    }

    private final Settings settings;
    private volatile String halted;

    IofClient(Settings settings) {
        this.settings = settings;
    }

    /** Why the gateway calls IoF no more, or {@code null} while it does. */
    String haltedReason() {
        return halted;
    }

    /**
     * Makes one check-in call, with {@code report} or with nothing ({@code null}), trying again
     * after 429, 5xx and no answer, up to the attempts the settings give. An answer's
     * {@code Retry-After} makes the wait before the next attempt longer, never shorter.
     */
    Answer checkIn(String deviceId, byte[] report) throws NoAnswer {
        String url = settings.iofUrl + "/connector/v1/devices/" + pathSegment(deviceId) + "/check-ins";
        long wait = settings.retry.toMillis();
        String last = "";
        for (int attempt = 1; attempt <= settings.attempts; attempt++) {
            if (halted != null) {
                throw new NoAnswer("the gateway has stopped calling IoF: " + halted, false);
            }
            long retryAfter = 0;
            try {
                return call(url, body(deviceId, report));
            } catch (IOException e) {
                last = e.getMessage();
                LOG.warning("attempt " + attempt + " of " + settings.attempts + " failed: " + last);
                if (e instanceof Refused) {
                    retryAfter = ((Refused) e).retryAfterMillis;
                }
            }
            if (attempt < settings.attempts) {
                try {
                    // A server that turns a fleet away answers 503 with Retry-After, so calling
                    // sooner would only add to what it can't serve.
                    Thread.sleep(Math.max(wait, retryAfter));
                } catch (InterruptedException e) {
                    Thread.currentThread().interrupt();
                    break;
                }
                wait *= 2;
            }
        }
        throw new NoAnswer("IoF did not take the check-in: " + last, false);
    }

    private byte[] body(String deviceId, byte[] report) {
        JSONObject body = new JSONObject();
        Map<String, String> fields = fieldsOf(deviceId);
        try {
            if (report != null) {
                body.put("report", Base64.getEncoder().encodeToString(report));
            }
            if (fields != null) {
                JSONObject values = new JSONObject();
                for (Map.Entry<String, String> field : fields.entrySet()) {
                    values.put(field.getKey(), field.getValue());
                }
                body.put("fields", values);
            }
        } catch (JSONException e) {
            throw new IllegalStateException(e); // Strings under string keys are always JSON.
        }
        return body.toString().getBytes(StandardCharsets.UTF_8);
    }

    /** A copy of the app's fields for the device without null names or values, or {@code null}. */
    private Map<String, String> fieldsOf(String deviceId) {
        try {
            Map<String, String> fields = settings.deviceFields.of(deviceId);
            if (fields == null) {
                return null;
            }
            Map<String, String> known = new LinkedHashMap<>();
            for (Map.Entry<String, String> field : fields.entrySet()) {
                if (field.getKey() != null && field.getValue() != null) {
                    known.put(field.getKey(), field.getValue());
                }
            }
            return known;
        } catch (RuntimeException e) {
            LOG.warning("could not find out the fields of device " + deviceId + ", so they are left out: " + e);
            return null;
        }
    }

    /** One call. An {@link IOException} is a failure worth repeating. */
    private Answer call(String url, byte[] body) throws IOException, NoAnswer {
        HttpURLConnection connection = (HttpURLConnection) new URL(url).openConnection();
        // An answer read to its end leaves the connection open for the next call to use.
        boolean readToItsEnd = false;
        try {
            // The key goes to IoF's URL and nowhere else.
            connection.setInstanceFollowRedirects(false);
            connection.setConnectTimeout((int) settings.timeout.toMillis());
            connection.setReadTimeout((int) settings.timeout.toMillis());
            connection.setRequestMethod("POST");
            connection.setRequestProperty("Authorization", "Bearer " + settings.connectorKey);
            connection.setRequestProperty("Content-Type", "application/json");
            connection.setDoOutput(true);
            connection.setFixedLengthStreamingMode(body.length);
            try (OutputStream out = connection.getOutputStream()) {
                out.write(body);
            }
            int status = connection.getResponseCode();
            byte[] answer;
            try (InputStream in = status < 400 ? connection.getInputStream() : connection.getErrorStream()) {
                answer = in == null ? new byte[0] : read(in);
                readToItsEnd = true;
            } catch (IOException e) {
                // The status alone says what to do with any other answer.
                if (status == 200) {
                    throw e;
                }
                answer = new byte[0];
            }
            if (status == 200) {
                return accepted(answer);
            }
            if (status == 400) {
                LOG.warning("IoF refused the report");
                return new Answer(true, null);
            }
            if (status == 413 || status == 414) {
                throw new NoAnswer("IoF answered " + status
                        + ": the report or the device ID is larger than IoF takes", true);
            }
            if (status == 429 || status >= 500) {
                throw new Refused("IoF answered " + status,
                        retryAfterMillis(connection.getHeaderField("Retry-After")));
            }
            halted = "IoF answered " + status + (status == 401 || status == 403
                    ? ": the connector key is wrong or revoked"
                    : ": IoF's URL may be wrong");
            LOG.severe(halted);
            throw new NoAnswer(halted, false);
        } finally {
            if (!readToItsEnd) {
                connection.disconnect();
            }
        }
    }

    /** A 429 or 5xx, worth repeating after at least its {@code Retry-After}. */
    private static final class Refused extends IOException {
        private static final long serialVersionUID = 1L;
        final long retryAfterMillis;

        Refused(String message, long retryAfterMillis) {
            super(message);
            this.retryAfterMillis = retryAfterMillis;
        }
    }

    /**
     * The milliseconds a {@code Retry-After} value says to wait, when it is a whole number of
     * seconds, as IoF sends; zero for none, or for an HTTP date, which IoF never sends.
     */
    static long retryAfterMillis(String value) {
        if (value == null || !value.trim().matches("[0-9]{1,15}")) {
            return 0;
        }
        return Long.parseLong(value.trim()) * 1000;
    }

    private static byte[] read(InputStream in) throws IOException {
        ByteArrayOutputStream bytes = new ByteArrayOutputStream();
        byte[] buffer = new byte[4096];
        for (int length = in.read(buffer); length >= 0; length = in.read(buffer)) {
            bytes.write(buffer, 0, length);
        }
        return bytes.toByteArray();
    }

    /**
     * The answer in a 200's body. A body that is not a check-in answer is a failure to repeat:
     * telling the device its report was delivered would drop it.
     */
    private static Answer accepted(byte[] body) throws IOException {
        try {
            Object set = new JSONObject(new String(body, StandardCharsets.UTF_8)).opt("flag_set");
            if (set == null || set == JSONObject.NULL) {
                return new Answer(false, null);
            }
            if (set instanceof String) {
                return new Answer(false, Base64.getDecoder().decode((String) set));
            }
        } catch (JSONException | IllegalArgumentException e) {
            // Falls through to the failure below.
        }
        throw new IOException("IoF answered 200 with a body that is not a check-in answer");
    }

    /** {@code text} as one URL path segment: every byte but the unreserved ones percent-encoded. */
    private static String pathSegment(String text) {
        StringBuilder segment = new StringBuilder();
        for (byte b : text.getBytes(StandardCharsets.UTF_8)) {
            char c = (char) (b & 0xff);
            if ((c >= 'a' && c <= 'z') || (c >= 'A' && c <= 'Z') || (c >= '0' && c <= '9')
                    || "-._~".indexOf(c) >= 0) {
                segment.append(c);
            } else {
                segment.append(String.format("%%%02X", (int) c));
            }
        }
        return segment.toString();
    }
}
