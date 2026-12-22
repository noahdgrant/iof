# Android BLE gateway library

A Java library that makes an Android app an IoF gateway for devices that reach IoF over Bluetooth Low Energy (IOF-144). The app is then the connector too: it connects to a device in range, carries the device's report to IoF and IoF's flag set to the device, and passes the [conformance suite](../../tests/conformance/README.md) against an unchanged server (IOF-82). "The phone" in the [BLE design](../../design/ble.md) says how it behaves.

A phone is often near a device where it has no network. The library holds the device's report until the phone can reach IoF, and the flag set IoF answers with until the device is in range again, across restarts of the app.

Android is the one platform so far. The library needs Android 8.0 (API 26) or later.

## Use it

The library is not published to a package repository yet. Add its sources to your app, `src/main/java` and `android`, or build the jar of `src/main/java` with `./mvnw package` and add `android` to your app.

```java
PhoneGateway gateway = new PhoneGateway(
        Settings.builder()
                .iofUrl(URI.create("https://iof.example"))
                .connectorKey(key)
                .attempts(2)
                .retry(Duration.ofSeconds(1))
                .timeout(Duration.ofSeconds(10))
                .linger(Duration.ofSeconds(5))
                .maxReportBytes(65536)
                .holdAnswers(Duration.ofHours(24))
                .build(),
        new File(context.getFilesDir(), "iof").toPath(),
        Clock.systemUTC());

// On a background thread, for each scan result of GattLink.SERVICE:
gateway.contact(AndroidGattLink.connect(context, device, Duration.ofSeconds(10)));

// On a background thread, when the phone gets a network:
int waiting = gateway.sync();
```

Your app scans, asks for the Bluetooth permissions, and decides when the gateway runs. Keep one `PhoneGateway` for a directory.

| Setting | Meaning |
|---|---|
| `iofUrl` | IoF's base URL, `http` or `https` with no query or fragment. Android refuses plain `http` unless your app allows it |
| `connectorKey` | The connector key. Keep it in the Android Keystore, give each phone its own, and revoke a lost phone's |
| `attempts` | How many times to make one check-in call before leaving it for later |
| `retry` | The wait before calling again after 429, 5xx or no answer. Each wait doubles, and is never shorter than the answer's `Retry-After` |
| `timeout` | How long to wait for IoF to answer one call |
| `linger` | How long to keep a connection open for the device's next message |
| `maxReportBytes` | The largest report to take from a device |
| `holdAnswers` | How long after IoF answered the phone may still give that answer to the device with no network. A held flag set can be from before a flag was disabled, so this bounds how stale it can be |

Every setting but `deviceFields` is required, because each depends on the fleet. The values above are only examples.

A device says only its ID and its report over BLE, so on its own the gateway cannot find out any of the device's fields, and its calls leave `fields` out. To send what your app knows about a device, such as the site its user works at, give `Settings.builder()` a `deviceFields`, which takes the device ID and returns a map of field name to text, or `null`. The gateway asks it before each call to IoF for the device, each attempt included, on the thread that called `contact` or `sync`, which can be long after the device was in range. Without it the gateway uses `DeviceFields.NONE`, which returns `null`. One that throws is taken as `null`, and the gateway logs why. A name or value that is `null` is left out. Return every value you know each time, since IoF replaces what it had with them and an empty one clears them. When you can't find them out, such as when the phone cannot reach your service, return `null`, and the call leaves `fields` out, so the device keeps the values it has. The [connector guide](../../docs/connector.md) says what IoF takes, and the [lookup design](../../design/lookup.md#from-the-connector) why.

After 401, 403 or an answer the protocol does not list, the gateway stops calling IoF, and `haltedReason()` says why. Tell your user. What it holds stays held, and a new `PhoneGateway` calls again. The library logs through `java.util.logging`.

For another Bluetooth API, fill in `GattLink`.

## The example app

[`example/`](example) is an app of one screen: enter IoF's URL and a connector key, press **Start**, and it connects to every device that advertises IoF's service while it is on screen. It syncs when the phone gets a network, or when you press **Sync**. It keeps the key in memory only.

Build it with a JDK and an Android SDK that has `platforms;android-35` and `build-tools;35.0.0`:

```sh
ANDROID_HOME=~/Android/Sdk example/build-apk.sh
adb install target/example.apk
```

The script signs with a new debug key each time, so uninstall the earlier build before you install another.

## Try it with a real device

No test runs the Android code, so a person should: this is the run with a real phone. You need a phone, and a device whose firmware has the [agent's BLE transport](../../docs/zephyr.md) and a Bluetooth controller. The STM32L476 Discovery kit of the [hardware tests](../../docs/hardware-tests.md) has no radio of its own, so it needs one added.

1. Run `iof-server` on your computer ([install guide](../../docs/install.md)) and make a connector key and a flag.
2. Join the phone to the server: `adb reverse tcp:8080 tcp:8080`, with the server's port in place of 8080. The example app allows plain HTTP to `127.0.0.1` only.
3. Install the app, enter `http://127.0.0.1:8080` and the key, and press **Start**.
4. Have the firmware advertise. Turn the flag on, and check that the device applies the set and that IoF shows its report.
5. To try holding: stop the server, let the device report, start the server, press **Sync** with the device off, then turn the device on.

## Test it

```sh
./mvnw verify
```

It needs the JDK in `.java-version` and, for the conformance test, a Rust toolchain: the test builds `iof-server` from [`server/`](../../server), or uses the one `IOF_CONFORMANCE_SERVER_PROGRAM` names. The tests need no phone. They run the gateway against emulated GATT peers and a stub of IoF's check-in call, and through the conformance suite. The Maven wrapper and the pinned JDK release are the [Leshan connector](../lwm2m-leshan/README.md)'s.
