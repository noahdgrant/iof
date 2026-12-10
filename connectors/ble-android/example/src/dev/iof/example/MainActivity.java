package dev.iof.example;

import android.Manifest;
import android.app.Activity;
import android.bluetooth.BluetoothAdapter;
import android.bluetooth.BluetoothDevice;
import android.bluetooth.BluetoothManager;
import android.bluetooth.le.BluetoothLeScanner;
import android.bluetooth.le.ScanCallback;
import android.bluetooth.le.ScanFilter;
import android.bluetooth.le.ScanResult;
import android.bluetooth.le.ScanSettings;
import android.content.pm.PackageManager;
import android.net.ConnectivityManager;
import android.net.Network;
import android.os.Build;
import android.os.Bundle;
import android.os.ParcelUuid;
import android.os.SystemClock;
import android.text.InputType;
import android.widget.Button;
import android.widget.EditText;
import android.widget.LinearLayout;
import android.widget.ScrollView;
import android.widget.TextView;
import dev.iof.connector.phone.GattLink;
import dev.iof.connector.phone.PhoneGateway;
import dev.iof.connector.phone.Settings;
import dev.iof.connector.phone.android.AndroidGattLink;
import java.io.File;
import java.io.IOException;
import java.net.URI;
import java.time.Clock;
import java.time.Duration;
import java.util.Collections;
import java.util.Map;
import java.util.concurrent.ConcurrentHashMap;
import java.util.concurrent.ExecutorService;
import java.util.concurrent.Executors;

/**
 * The smallest app that is an IoF gateway: while it is on screen it scans for devices, runs a
 * contact with each, and syncs when the phone gets a network. It keeps the connector key in memory
 * only; a real app keeps it in the Android Keystore.
 */
@SuppressWarnings({"deprecation", "MissingPermission"})
public final class MainActivity extends Activity {

    // These are this example's choices. An app takes each from what its fleet needs.
    private static final Duration RADIO_TIMEOUT = Duration.ofSeconds(10);
    private static final Duration PAUSE_PER_DEVICE = Duration.ofSeconds(30);

    private final ExecutorService radio = Executors.newCachedThreadPool();
    private final Map<String, Long> lastContact = new ConcurrentHashMap<>();
    private volatile PhoneGateway gateway;
    private BluetoothLeScanner scanner;
    private ConnectivityManager.NetworkCallback network;
    private TextView log;

    private final ScanCallback found = new ScanCallback() {
        @Override
        public void onScanResult(int callbackType, ScanResult result) {
            BluetoothDevice device = result.getDevice();
            long now = SystemClock.elapsedRealtime();
            Long last = lastContact.get(device.getAddress());
            if (last != null && now - last < PAUSE_PER_DEVICE.toMillis()) {
                return;
            }
            lastContact.put(device.getAddress(), now);
            radio.execute(() -> contact(device));
        }

        @Override
        public void onScanFailed(int errorCode) {
            say("The scan failed: " + errorCode);
        }
    };

    @Override
    protected void onCreate(Bundle saved) {
        super.onCreate(saved);
        LinearLayout page = new LinearLayout(this);
        page.setOrientation(LinearLayout.VERTICAL);
        EditText url = field(page, "IoF's URL", InputType.TYPE_TEXT_VARIATION_URI);
        EditText key = field(page, "Connector key", InputType.TYPE_TEXT_VARIATION_PASSWORD);
        button(page, "Start", () -> start(url.getText().toString(), key.getText().toString()));
        button(page, "Sync", this::sync);
        log = new TextView(this);
        page.addView(log);
        ScrollView scroll = new ScrollView(this);
        scroll.addView(page);
        // Android 15 draws the page behind the title and system bars unless it is kept clear of them.
        scroll.setFitsSystemWindows(true);
        setContentView(scroll);
        requestPermissions(permissions(), 0);
    }

    @Override
    protected void onDestroy() {
        if (scanner != null) {
            scanner.stopScan(found);
        }
        if (network != null) {
            getSystemService(ConnectivityManager.class).unregisterNetworkCallback(network);
        }
        radio.shutdownNow();
        super.onDestroy();
    }

    private static String[] permissions() {
        return Build.VERSION.SDK_INT >= 31
                ? new String[] {Manifest.permission.BLUETOOTH_SCAN, Manifest.permission.BLUETOOTH_CONNECT}
                : new String[] {Manifest.permission.ACCESS_FINE_LOCATION};
    }

    private void start(String url, String key) {
        for (String permission : permissions()) {
            if (checkSelfPermission(permission) != PackageManager.PERMISSION_GRANTED) {
                requestPermissions(permissions(), 0);
                return;
            }
        }
        BluetoothAdapter adapter = getSystemService(BluetoothManager.class).getAdapter();
        if (gateway != null || adapter == null || !adapter.isEnabled()) {
            say(gateway != null ? "Already started" : "Turn Bluetooth on");
            return;
        }
        try {
            gateway = new PhoneGateway(
                    Settings.builder()
                            .iofUrl(URI.create(url.trim()))
                            .connectorKey(key.trim())
                            .attempts(2)
                            .retry(Duration.ofSeconds(1))
                            .timeout(Duration.ofSeconds(10))
                            .linger(Duration.ofSeconds(5))
                            .maxReportBytes(65536)
                            .holdAnswers(Duration.ofHours(24))
                            .build(),
                    new File(getFilesDir(), "iof").toPath(),
                    Clock.systemUTC());
        } catch (IOException | IllegalArgumentException e) {
            say("Not started: " + e.getMessage());
            return;
        }
        network = new ConnectivityManager.NetworkCallback() {
            @Override
            public void onAvailable(Network available) {
                sync();
            }
        };
        getSystemService(ConnectivityManager.class).registerDefaultNetworkCallback(network);
        scanner = adapter.getBluetoothLeScanner();
        scanner.startScan(
                Collections.singletonList(new ScanFilter.Builder()
                        .setServiceUuid(new ParcelUuid(GattLink.SERVICE))
                        .build()),
                new ScanSettings.Builder().setScanMode(ScanSettings.SCAN_MODE_LOW_LATENCY).build(),
                found);
        say("Scanning");
    }

    private void contact(BluetoothDevice device) {
        try {
            gateway.contact(AndroidGattLink.connect(this, device, RADIO_TIMEOUT));
            say("Contact with " + device.getAddress() + " ended" + halted());
        } catch (IOException e) {
            say(device.getAddress() + ": " + e.getMessage());
        }
    }

    private void sync() {
        PhoneGateway current = gateway;
        if (current == null) {
            return;
        }
        radio.execute(() -> {
            try {
                say("Synced; devices still waiting for IoF: " + current.sync() + halted());
            } catch (IOException e) {
                say("Sync failed: " + e.getMessage());
            }
        });
    }

    private String halted() {
        String why = gateway.haltedReason();
        return why == null ? "" : ". Stopped calling IoF: " + why;
    }

    private void say(String line) {
        runOnUiThread(() -> log.append(line + "\n"));
    }

    private EditText field(LinearLayout page, String hint, int type) {
        EditText field = new EditText(this);
        field.setHint(hint);
        field.setInputType(InputType.TYPE_CLASS_TEXT | type);
        page.addView(field);
        return field;
    }

    private void button(LinearLayout page, String text, Runnable action) {
        Button button = new Button(this);
        button.setText(text);
        button.setOnClickListener(unused -> action.run());
        page.addView(button);
    }
}
