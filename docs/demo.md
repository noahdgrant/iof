# Try the web UI: one command, no hardware

<!-- group: Get started -->

Run IoF with its web UI, sign in, and look at sample flags, simulated devices that check in, custom fields and a plugin. One `docker run` does it, from the published demo image, `iof-demo`. You need Docker and a browser; no checkout of this repository.

**The demo image is not for production.** It serves plain HTTP, signs you in through a test identity provider with a password written below, and makes its signing key, operator key and the provider's secrets anew at each start, keeping none of them, nor the database. It says so in its log at start and in a banner on every page. To run IoF for real, follow the [install guide](install.md).

## 1. Start it

```sh
docker run --rm -p 127.0.0.1:8080:8080 -p 127.0.0.1:5556:5556 ghcr.io/noahdgrant/iof-demo
```

Port 8080 is the web UI and 5556 [Dex](https://dexidp.io), the identity provider you sign in with. Both are published on your own machine's loopback address alone, so nothing else on your network reaches them. Keep the `127.0.0.1:` in front of each: without it, anyone on your network could sign in as the system admin with the password below. Your browser reaches both, and the server reaches Dex at the same address, so publish each port as itself.

The image makes its keys, builds the simulated devices with the new signing key's public half, starts the server and Dex, installs the rollout schedules plugin, defines the fields, starts the devices and creates the sample flags, each with the `iof` tool as an operator would. When it is ready its log says:

```
iof-demo: ready: open http://localhost:8080 and sign in as you@example.com with the password try-iof
```

## 2. Sign in

Open <http://localhost:8080>, choose to sign in, and give Dex `you@example.com` and the password `try-iof`. That person is a system admin, so every page and action is open to you. Use `localhost`, not `127.0.0.1`: the sign-in comes back to `http://localhost:8080`. Chromium and Firefox keep the sign-in over plain HTTP on `localhost`; Safari may not, so use one of the other two.

## 3. Look around

- **Flags**: one flag in each state, each with an owner team:

  | Flag | State |
  |---|---|
  | `new-greeting` | On for the group `eu-west`. The devices' firmware declares it, so they show it running |
  | `faster-sync` | On for every device |
  | `low-power-radio` | Off for every device |
  | `verbose-logging` | On for the devices `linux-4` and `linux-7` |
  | `new-radio-driver` | On for every device, limited to firmware 2.0.0 and later on hardware `r3` |
  | `legacy-pairing` | Closed as kept: the behaviour stays in the firmware for good |

  Only `new-greeting` is in the devices' firmware; the others show their settings, as a flag no device has yet does.
- **Devices**: 24 devices, `linux-1` to `linux-24`, are the [Linux sample](../samples/linux/serial/README.md), a real program with the IoF agent in it, each reaching the server through the [serial connector](../connectors/serial/README.md). They run firmware 1.0.0 to 2.1.0 on hardware `r1`, `r2` and `r3`, as [`samples/demo/devices.txt`](../samples/demo/devices.txt) lists them. Each has confirmed `new-greeting`, or reports it off.
- **Fields**: each device has a `region`, `eu-west`, `us-east` or `ap-south`, defined under Device fields, and each flag an `owner-team`, defined under Project settings and shown in each flag's Details. Each has its list of choices.
- **Groups**: `eu-west` holds the eight devices whose `region` is `eu-west`, among them `linux-1`, `linux-3` and `linux-6`.
- **Stale flags**: enter 0 days closed as kept, and `legacy-pairing` is listed: a check to take out of the firmware.
- **Plugins**: the rollout schedules plugin is installed and off, and granted the project. Open it and turn it on, and Rollout schedules appears under Release, to give a percentage rollout steps.

Turn `new-greeting` on for every device, and within a few seconds every device confirms it. Set a device's `region` to `eu-west`, and it joins the group and gets the flag. The [quickstart](quickstart.md) shows what a device does with a flag, in a terminal: how it reverts a flag that fails, and how a schedule rolls one out.

## Stop it

Press Ctrl-C in the terminal that runs it. Everything it made is gone.

## Other ports

Where 8080 or 5556 is taken, choose others with `IOF_DEMO_PORT` and `IOF_DEMO_DEX_PORT`, and publish each as itself:

```sh
docker run --rm -e IOF_DEMO_PORT=9080 -e IOF_DEMO_DEX_PORT=9556 \
  -p 127.0.0.1:9080:9080 -p 127.0.0.1:9556:9556 ghcr.io/noahdgrant/iof-demo
```

## How it works

[`samples/demo`](../samples/demo/README.md) holds what the image runs and its Dex configuration, and the `demo` stage of the [Dockerfile](../Dockerfile) builds it. The server is the released `iof-server` with two settings a production install leaves off: `insecure_http`, and `not_for_production`, which puts the line in its log and the banner on its pages. It accepts Dex's `http://` issuer only because both are set and the issuer is on a loopback address ([server design](../design/server.md#configuration)).
