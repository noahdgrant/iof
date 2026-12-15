package dev.iof.connector.phone;

import java.net.URI;
import java.time.Duration;

/**
 * What the gateway needs from the app. Each value depends on the fleet, so every one must be given
 * and none has a default, but for {@link Builder#deviceFields}, which sends no fields until you
 * give it.
 */
public final class Settings {

    final String iofUrl;
    final String connectorKey;
    final int attempts;
    final Duration retry;
    final Duration timeout;
    final Duration linger;
    final int maxReportBytes;
    final Duration holdAnswers;
    final DeviceFields deviceFields;

    private Settings(Builder builder) {
        iofUrl = baseUrl(given(builder.iofUrl, "iofUrl"));
        connectorKey = key(given(builder.connectorKey, "connectorKey"));
        attempts = atLeastOne(given(builder.attempts, "attempts"), "attempts");
        retry = notNegative(given(builder.retry, "retry"), "retry");
        timeout = positive(given(builder.timeout, "timeout"), "timeout");
        linger = positive(given(builder.linger, "linger"), "linger");
        maxReportBytes = atLeastOne(given(builder.maxReportBytes, "maxReportBytes"), "maxReportBytes");
        holdAnswers = notNegative(given(builder.holdAnswers, "holdAnswers"), "holdAnswers");
        deviceFields = given(builder.deviceFields, "deviceFields");
    }

    public static Builder builder() {
        return new Builder();
    }

    private static <T> T given(T value, String name) {
        if (value == null) {
            throw new IllegalArgumentException(name + " is not set");
        }
        return value;
    }

    private static int atLeastOne(int value, String name) {
        if (value < 1) {
            throw new IllegalArgumentException(name + " must be at least 1");
        }
        return value;
    }

    private static Duration notNegative(Duration value, String name) {
        if (value.isNegative()) {
            throw new IllegalArgumentException(name + " must not be negative");
        }
        return value;
    }

    private static Duration positive(Duration value, String name) {
        if (value.compareTo(Duration.ofMillis(1)) < 0) {
            throw new IllegalArgumentException(name + " must be at least a millisecond");
        }
        return value;
    }

    private static String baseUrl(URI url) {
        boolean web = "http".equalsIgnoreCase(url.getScheme()) || "https".equalsIgnoreCase(url.getScheme());
        if (!web || url.getHost() == null || url.getRawQuery() != null || url.getRawFragment() != null) {
            throw new IllegalArgumentException(
                    url + " is not IoF's base URL: it needs http or https, a host, and no query or fragment");
        }
        return url.toString().replaceAll("/+$", "");
    }

    /** The error never holds the key. */
    private static String key(String key) {
        if (key.isEmpty() || !key.chars().allMatch(c -> c > ' ' && c < 127)) {
            throw new IllegalArgumentException("connectorKey may hold only printable ASCII without spaces");
        }
        return key;
    }

    /** Collects the settings; {@link #build} refuses one that is missing or cannot work. */
    public static final class Builder {
        private URI iofUrl;
        private String connectorKey;
        private Integer attempts;
        private Duration retry;
        private Duration timeout;
        private Duration linger;
        private Integer maxReportBytes;
        private Duration holdAnswers;
        private DeviceFields deviceFields = DeviceFields.NONE;

        private Builder() {}

        /** IoF's base URL, such as {@code https://iof.example}. */
        public Builder iofUrl(URI url) {
            iofUrl = url;
            return this;
        }

        /** The connector key, sent only as the check-in call's bearer token. */
        public Builder connectorKey(String key) {
            connectorKey = key;
            return this;
        }

        /** How many times to make one check-in call before leaving it for later. */
        public Builder attempts(int count) {
            attempts = count;
            return this;
        }

        /** The wait before calling again after 429, 5xx or no answer. Each wait doubles. */
        public Builder retry(Duration wait) {
            retry = wait;
            return this;
        }

        /** How long to wait for IoF to answer one call. */
        public Builder timeout(Duration wait) {
            timeout = wait;
            return this;
        }

        /** How long to keep a connection open for the device's next message. */
        public Builder linger(Duration wait) {
            linger = wait;
            return this;
        }

        /** The largest report to take from a device. */
        public Builder maxReportBytes(int bytes) {
            maxReportBytes = bytes;
            return this;
        }

        /**
         * How long after IoF answered the phone may still hand that answer to the device without
         * asking IoF again. A held flag set can be from before a flag was disabled, so this bounds how stale it is.
         */
        public Builder holdAnswers(Duration age) {
            holdAnswers = age;
            return this;
        }

        /**
         * What your app knows about each device and the device does not, sent with each check-in
         * call as {@link DeviceFields#of} says. {@link DeviceFields#NONE} until you give it.
         */
        public Builder deviceFields(DeviceFields fields) {
            deviceFields = fields;
            return this;
        }

        public Settings build() {
            return new Settings(this);
        }
    }
}
