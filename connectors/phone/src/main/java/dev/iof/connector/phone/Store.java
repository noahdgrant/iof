package dev.iof.connector.phone;

import java.io.IOException;
import java.nio.charset.StandardCharsets;
import java.nio.file.DirectoryStream;
import java.nio.file.Files;
import java.nio.file.NoSuchFileException;
import java.nio.file.Path;
import java.nio.file.StandardCopyOption;
import java.security.MessageDigest;
import java.security.NoSuchAlgorithmException;
import java.util.ArrayList;
import java.util.Base64;
import java.util.List;
import java.util.logging.Logger;
import org.json.JSONException;
import org.json.JSONObject;

/**
 * What the phone holds for each device, one file per device, so that it survives the app. A file is
 * named for a hash of the device ID, because anyone in radio range chooses that ID.
 */
final class Store {

    private static final Logger LOG = Logger.getLogger(Store.class.getName());

    /** What is held for one device. */
    static final class Entry {
        final String deviceId;
        /** Whether the device checked in and IoF has not answered for it. */
        boolean due;
        /** The newest report IoF has not answered, or {@code null}. */
        byte[] report;
        /** A report IoF answered whose answer the device has not been told, or {@code null}. */
        byte[] answeredReport;
        boolean refused;
        /** A flag set the device has not been given, or {@code null}. */
        byte[] flagSet;
        /** When IoF last answered, in milliseconds since 1970. */
        long answeredAt;

        Entry(String deviceId) {
            this.deviceId = deviceId;
        }

        private boolean empty() {
            return !due && report == null && answeredReport == null && flagSet == null;
        }
    }

    private final Path directory;

    Store(Path directory) throws IOException {
        this.directory = Files.createDirectories(directory);
    }

    /** What is held for {@code deviceId}, empty when nothing is. */
    Entry load(String deviceId) throws IOException {
        Entry entry = read(file(deviceId));
        return entry == null ? new Entry(deviceId) : entry;
    }

    /** The devices whose check-in IoF has not answered. */
    List<String> due() throws IOException {
        List<String> due = new ArrayList<>();
        try (DirectoryStream<Path> files = Files.newDirectoryStream(directory, "*.json")) {
            for (Path file : files) {
                Entry entry = read(file);
                if (entry != null && entry.due) {
                    due.add(entry.deviceId);
                }
            }
        }
        return due;
    }

    /** Replaces what is held for the entry's device, whole or not at all. */
    void save(Entry entry) throws IOException {
        Path file = file(entry.deviceId);
        if (entry.empty()) {
            Files.deleteIfExists(file);
            return;
        }
        JSONObject json = new JSONObject();
        try {
            json.put("device_id", entry.deviceId);
            json.put("due", entry.due);
            json.put("report", encode(entry.report));
            json.put("answered_report", encode(entry.answeredReport));
            json.put("refused", entry.refused);
            json.put("flag_set", encode(entry.flagSet));
            json.put("answered_at", entry.answeredAt);
        } catch (JSONException e) {
            throw new IOException(e);
        }
        Path partial = directory.resolve(file.getFileName() + ".tmp");
        Files.write(partial, json.toString().getBytes(StandardCharsets.UTF_8));
        Files.move(partial, file, StandardCopyOption.ATOMIC_MOVE);
    }

    /** The entry in {@code file}, or {@code null} when there is none. A damaged file is deleted. */
    private Entry read(Path file) throws IOException {
        try {
            JSONObject json = new JSONObject(new String(Files.readAllBytes(file), StandardCharsets.UTF_8));
            Entry entry = new Entry(json.getString("device_id"));
            entry.due = json.getBoolean("due");
            entry.report = decode(json, "report");
            entry.answeredReport = decode(json, "answered_report");
            entry.refused = json.getBoolean("refused");
            entry.flagSet = decode(json, "flag_set");
            entry.answeredAt = json.getLong("answered_at");
            return entry;
        } catch (NoSuchFileException e) {
            return null;
        } catch (JSONException | IllegalArgumentException e) {
            // The device still holds any report it was not told was delivered.
            LOG.warning("dropped a damaged file of the store: " + e.getMessage());
            Files.delete(file);
            return null;
        }
    }

    private static String encode(byte[] bytes) {
        return bytes == null ? null : Base64.getEncoder().encodeToString(bytes);
    }

    private static byte[] decode(JSONObject json, String name) throws JSONException {
        return json.has(name) ? Base64.getDecoder().decode(json.getString(name)) : null;
    }

    private Path file(String deviceId) {
        try {
            StringBuilder name = new StringBuilder();
            for (byte b : MessageDigest.getInstance("SHA-256")
                    .digest(deviceId.getBytes(StandardCharsets.UTF_8))) {
                name.append(String.format("%02x", b));
            }
            return directory.resolve(name.append(".json").toString());
        } catch (NoSuchAlgorithmException e) {
            throw new IllegalStateException(e); // Every Java and Android platform has SHA-256.
        }
    }
}
