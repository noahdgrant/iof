# Zephyr sample: flag sets over the application's LwM2M client

A Zephyr application you can copy: it takes IoF from its [`west.yml`](west.yml), as your application will, starts the agent, and passes the events of its own LwM2M client to the agent's LwM2M transport. It logs a new greeting while the flag `new-greeting` is on, and confirms that flag once the greeting has run (IOF-146). The [Zephyr guide](../../../docs/zephyr.md) explains each step.

```mermaid
flowchart LR
    O[iof] --> S[iof-server]
    S <--> C[Leshan connector]
    C <-->|LwM2M| D[This application]
```

| File | What it is |
|---|---|
| [`src/main.c`](src/main.c) | The device ID, the agent's start, the LwM2M client and its events, the report loop and the greeting |
| [`flags/`](flags) | The application's flags, one file each: `new-greeting` changes while it runs, `new-radio-profile` at the next restart |
| `src/operator_key.inc` | The public key the application accepts flag sets from |
| [`prj.conf`](prj.conf) | The agent's settings, the LwM2M object it uses, and the LwM2M server's URI |
| [`west.yml`](west.yml) | Zephyr 4.3 with the `mbedtls` and `zcbor` modules, and IoF pinned to a release tag |
| [`boards/`](boards) | For `native_sim`: the flash partition IoF stores flags in, and sockets through the host's |
| [`Kconfig`](Kconfig) | The sample's own setting, `CONFIG_APP_LWM2M_SERVER` |

## What you need

- The [Zephyr SDK](https://docs.zephyrproject.org/latest/develop/getting_started/index.html) and `west`, on Linux.
- To run it, an IoF server, and an Eclipse Leshan server with IoF's [Leshan connector](../../../connectors/lwm2m-leshan/README.md) attached, configured with the object ID in `prj.conf`, `CONFIG_IOF_LWM2M_OBJECT_ID`.

## Build it

Make a west workspace with a copy of the sample as its manifest, then build for `native_sim`:

```sh
mkdir ~/iof-zephyr
cp -R samples/zephyr/lwm2m ~/iof-zephyr/app
cd ~/iof-zephyr
west init -l app
west update
pip install -r zephyr/scripts/requirements.txt
west build -b native_sim app
```

West fetches IoF at the tag `west.yml` pins, not your checkout. The checks build the sample the same way, but with the checkout in place of the tag.

## Run it

Before you run it, give it your operator's public key: replace `src/operator_key.inc` in `app` with the 65 bytes the [install guide](../../../docs/install.md#3-write-the-configuration-and-the-signing-key) prints, and build again. The file in the repository holds the public half of IoF's test key, whose private half is published, so a device that keeps it accepts flag sets anyone can sign. Set the key ID in `src/main.c` to the one in the server's `[signer]`.

Start the IoF server and the Leshan server with the connector, with the Leshan server listening for CoAP on port 5683 of your computer. Then run the application:

```sh
build/zephyr/zephyr.exe
```

It registers with `coap://127.0.0.1:5683` under its hardware ID in hex, which is both its LwM2M endpoint name and its device ID. Once it has checked in, `iof device list` shows it. Create the flag and turn it on:

```sh
iof flag create new-greeting
iof flag set new-greeting on
```

The application logs `new-greeting is now on`, then `hello from the new greeting` every few seconds, and `iof device show <its ID>` reports the flag confirmed. Turn it off with `iof flag set new-greeting off`.

## When you copy it

- Keep your own public key, and keep the signing key off the device.
- The values in `prj.conf` are this sample's, not advice: the [Zephyr guide](../../../docs/zephyr.md#2-set-the-agents-settings) says what each one decides. Choose an LwM2M object ID no other object of your client uses, and tell the integrator, who configures the connector with it.
- Set `CONFIG_APP_LWM2M_SERVER` to your device server. The sample registers with no security; yours should not.
- On `native_sim` the sample's crash test finds no crash, so a crash reverts nothing. Never build that test for a real board: a chip that reports no crash reset cause needs a test of your own, as `src/main.c` says.
- On a real board, give the `iof,partition` chosen node a flash partition of its own, as [`boards/native_sim.overlay`](boards/native_sim.overlay) does.
