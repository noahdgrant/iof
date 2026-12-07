package dev.iof.connector.phone;

import java.io.BufferedReader;
import java.io.IOException;
import java.io.InputStreamReader;
import java.net.URI;
import java.nio.charset.StandardCharsets;
import java.nio.file.Files;
import java.nio.file.Path;
import java.time.Clock;
import java.time.Duration;
import java.util.Comparator;
import java.util.HashMap;
import java.util.Map;
import java.util.concurrent.TimeUnit;
import java.util.stream.Stream;
import org.json.JSONObject;

/**
 * The adapter the connector conformance suite drives (connectors/conformance/README.md): the phone's
 * gateway against emulated devices, each speaking the IoF GATT service's chunks and opcodes.
 */
public final class Adapter {

    /** The suite's time limit covers two retries. */
    private static final int ATTEMPTS = 4;

    private final Map<String, EmulatedDevice> devices = new HashMap<>();
    private final Map<String, Thread> contacts = new HashMap<>();
    private PhoneGateway gateway;

    public static void main(String[] args) throws Exception {
        Path store = Files.createTempDirectory("iof-phone-adapter");
        Adapter adapter = new Adapter();
        BufferedReader requests = new BufferedReader(new InputStreamReader(System.in, StandardCharsets.UTF_8));
        for (String line = requests.readLine(); line != null; line = requests.readLine()) {
            JSONObject request = new JSONObject(line);
            JSONObject reply = new JSONObject().put("id", request.get("id")).put("ok", true);
            String op = request.getString("op");
            try {
                switch (op) {
                    case "start":
                        adapter.start(request, store);
                        break;
                    case "device_send":
                        adapter.send(request);
                        break;
                    case "device_receive":
                        adapter.receive(request, reply);
                        break;
                    case "stop":
                        break;
                    default:
                        throw new IllegalArgumentException("unknown op " + op);
                }
            } catch (Exception e) {
                reply.put("ok", false).put("error", e.toString());
            }
            System.out.println(reply);
            System.out.flush();
            if (op.equals("stop")) {
                break;
            }
        }
        try (Stream<Path> files = Files.walk(store)) {
            for (Path file : files.sorted(Comparator.reverseOrder()).toArray(Path[]::new)) {
                Files.deleteIfExists(file);
            }
        }
        System.exit(0);
    }

    private void start(JSONObject request, Path store) throws IOException {
        gateway = new PhoneGateway(
                Settings.builder()
                        .iofUrl(URI.create(request.getString("iof_url")))
                        .connectorKey(request.getString("connector_key"))
                        .attempts(ATTEMPTS)
                        .retry(Duration.ofMillis(100))
                        .timeout(Duration.ofSeconds(5))
                        .linger(Duration.ofMillis(200))
                        .maxReportBytes(1 << 20)
                        .holdAnswers(Duration.ofMinutes(5))
                        .build(),
                store,
                Clock.systemUTC());
    }

    /**
     * The phone comes into range of the device and connects, once any contact with it has ended,
     * which it does after the linger.
     */
    private void send(JSONObject request) throws InterruptedException {
        String id = request.getString("device_id");
        EmulatedDevice device = devices.computeIfAbsent(id, EmulatedDevice::new);
        Thread before = contacts.get(id);
        if (before != null) {
            before.join(TimeUnit.SECONDS.toMillis(30));
        }
        if (request.has("report")) {
            device.report(unhex(request.getString("report")));
        }
        EmulatedDevice.Link link = device.connect();
        Thread contact = new Thread(() -> {
            try {
                gateway.contact(link);
            } catch (IOException e) {
                System.err.println("contact failed: " + e);
            }
        });
        contacts.put(id, contact);
        contact.start();
    }

    private void receive(JSONObject request, JSONObject reply) throws InterruptedException {
        EmulatedDevice device = devices.get(request.getString("device_id"));
        EmulatedDevice.Received next = device == null
                ? null
                : device.received.poll(request.getLong("timeout_ms"), TimeUnit.MILLISECONDS);
        if (next == null) {
            reply.put("received", "nothing");
        } else if (next.flagSet == null) {
            reply.put("received", "refusal");
        } else {
            reply.put("received", "set").put("flag_set", hex(next.flagSet));
        }
    }

    private static byte[] unhex(String text) {
        byte[] bytes = new byte[text.length() / 2];
        for (int i = 0; i < bytes.length; i++) {
            bytes[i] = (byte) Integer.parseInt(text.substring(2 * i, 2 * i + 2), 16);
        }
        return bytes;
    }

    private static String hex(byte[] bytes) {
        StringBuilder text = new StringBuilder();
        for (byte b : bytes) {
            text.append(String.format("%02x", b));
        }
        return text.toString();
    }
}
