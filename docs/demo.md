# Try the web UI: one command, no hardware

<!-- group: Learn IoF -->

Run IoF with its web UI, sign in, and look at eight flags that each show one thing IoF does, on simulated devices that run them. One `docker run` does it, from the published demo image, `iof-demo`. You need Docker and a browser; no checkout of this repository.

**The demo image is not for production.** It serves plain HTTP, signs people in through a test identity provider with a password written below, and makes its signing key, operator key and the provider's secrets anew at each start, keeping none of them, nor the database. It says so in its log at start and in a banner on every page. To run IoF for real, follow the [install guide](install.md).

## 1. Start it

```sh
docker run --rm -p 127.0.0.1:8080:8080 -p 127.0.0.1:5556:5556 ghcr.io/noahdgrant/iof-demo
```

Port 8080 is the web UI and 5556 [Dex](https://dexidp.io), the identity provider you sign in with. Both are published on your own machine's loopback address alone, so nothing else on your network reaches them. Keep the `127.0.0.1:` in front of each: without it, anyone on your network could sign in as the system admin with the password below. Your browser reaches both, and the server reaches Dex at the same address, so publish each port as itself.

The image makes its keys, builds the simulated devices with the new signing key's public half, starts the server and Dex, turns on the rollout schedules plugin, adds people, teams, fields and sample flags, and starts the devices, each with the `iof` tool as an operator would. When it is ready its log says who can sign in:

```
iof-demo: ready: open http://localhost:8080 and sign in with the password try-iof as one of:
iof-demo:   you@example.com, system admin
iof-demo:   pat@example.com, project admin
iof-demo:   fran@example.com, member in the team firmware
iof-demo:   ray@example.com, member in the team radio
iof-demo:   vic@example.com, viewer
```

## 2. Sign in

Open <http://localhost:8080>, choose to sign in, and give Dex `you@example.com` and the password `try-iof`. That person is a system admin, so every page and action is open to you. Use `localhost`, not `127.0.0.1`: the sign-in comes back to `http://localhost:8080`. Chromium and Firefox keep the sign-in over plain HTTP on `localhost`; Safari may not, so use one of the other two.

Everyone below signs in with the password `try-iof`:

| Sign in as | Level | Team | Can change |
|---|---|---|---|
| `you@example.com` | System admin | | Everything, and the install |
| `pat@example.com` | Project admin | | Everything in the project |
| `fran@example.com` | Member | `firmware` | The flags `firmware` owns, and flags they create |
| `ray@example.com` | Member | `radio` | The flags `radio` owns, and flags they create |
| `vic@example.com` | Viewer | | Nothing |

To see the difference, sign out and in again as `fran@example.com`: `new-greeting` can be turned on for every device, and `new-radio-driver`, which `radio` owns, can't. A private window lets you stay signed in as two people at once.

## 3. Click through the flags

Each flag shows one thing, and its description says what to try. The devices run each flag they show as on, confirmed or reverted.

| Flag | Owned by | What it shows | Try |
|---|---|---|---|
| `new-greeting` | `firmware` | A healthy flag: on for the group `eu-west`, and confirmed by every device in it | Turn it on for every device. The rest confirm it within a few seconds |
| `new-radio-driver` | `radio` | Limits: on for every device, but only hardware `r3` on firmware 2.0.0 and later may have it | Open `linux-1` to see why it is off there |
| `quick-boot` | `firmware` | A flag only new firmware has: on for every device, and only those on firmware 2.1.0 declare it | Open a device on older firmware: the flag is unsupported there |
| `radio-power-save` | `radio` | A disabled flag: it was on for every device, and was turned off on all of them at once | Enable it. It stays off until you turn it on again |
| `rapid-sync` | `radio` | A flag that failed: on for every device, and `linux-5`, `linux-14` and `linux-22` failed its trial and turned it off by themselves | Retry it. `linux-5` and `linux-14` pass the second time, and `linux-22` fails again |
| `smart-sampling` | `firmware` | A percentage under a rollout schedule: 25%, then 50% after 5 minutes, 75% after 30 more, held for 30 days before every device | Open Rollout schedules, and pause or resume it |
| `verbose-logging` | `firmware` | On for two devices only, `linux-4` and `linux-7` | Turn it on for one more device |
| `legacy-pairing` | `radio` | A finished flag, closed as kept: on for good on every device. The Flags page lists closed flags when you ask for them | On Stale flags, enter 0 days closed as kept, and it is listed: a check to take out of the firmware |

The three devices that failed `rapid-sync` are set to fail it, so that you can see it. The trial, the revert and the report are the agent's own.

## 4. Look around

- **Devices**: 24 devices, `linux-1` to `linux-24`, each a real program with the IoF agent in it, built on the [Linux sample](../samples/linux/serial/README.md) and reaching the server through the [serial connector](../connectors/serial/README.md). They run firmware 1.0.0 to 2.1.0 on hardware `r1`, `r2` and `r3`, as [`samples/demo/devices.txt`](../samples/demo/devices.txt) lists them. They have no radio or sensor, so the flags change what they print.
- **Fields**: each device has a `region`, `eu-west`, `us-east` or `ap-south`, defined under Device fields, and each flag a `risk`, `low`, `medium` or `high`, defined under Project settings and shown in each flag's Details. Each has its list of choices.
- **Groups**: `eu-west` holds the devices whose `region` is `eu-west`, among them `linux-1`, `linux-3` and `linux-6`. Set another device's `region` to `eu-west`, and it joins the group and gets `new-greeting`.
- **Teams**: `firmware`, with Fran, and `radio`, with Ray. Each flag is owned by one of the two.
- **Plugins**: the rollout schedules plugin is on and granted the project, which is why Rollout schedules is under Release.

The [quickstart](quickstart.md) shows what a device does with a flag in a terminal, and the [tour](tour.md) goes through the web UI's pages.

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
