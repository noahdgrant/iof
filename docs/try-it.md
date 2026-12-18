# Try the web UI: one command, no hardware

<!-- group: Get started -->

Run IoF with its web UI, sign in, and look at sample flags and simulated devices that check in. One `docker run` does it, from the published try-it image, `iof-try`. You need Docker and a browser; no checkout of this repository.

**The try-it image is not for production.** It serves plain HTTP, signs you in through a test identity provider with a password written below, and makes its signing key, operator key and the provider's secrets anew at each start, keeping none of them, nor the database. It says so in its log at start and in a banner on every page. To run IoF for real, follow the [install guide](install.md).

## 1. Start it

```sh
docker run --rm -p 127.0.0.1:8080:8080 -p 127.0.0.1:5556:5556 ghcr.io/noahdgrant/iof-try
```

Port 8080 is the web UI and 5556 [Dex](https://dexidp.io), the identity provider you sign in with. Both are published on your own machine's loopback address alone, so nothing else on your network reaches them. Keep the `127.0.0.1:` in front of each: without it, anyone on your network could sign in as the install admin with the password below. Your browser reaches both, and the server reaches Dex at the same address, so publish each port as itself.

The image makes its keys, builds three simulated devices with the new signing key's public half, starts the server, Dex and the devices, and creates the sample flags. When it is ready its log says:

```
iof-try: ready: open http://localhost:8080 and sign in as you@example.com with the password try-iof
```

## 2. Sign in

Open <http://localhost:8080>, choose to sign in, and give Dex `you@example.com` and the password `try-iof`. That person is an install admin, so every page and action is open to you. Use `localhost`, not `127.0.0.1`: the sign-in comes back to `http://localhost:8080`. Chromium and Firefox keep the sign-in over plain HTTP on `localhost`; Safari may not, so use one of the other two.

## 3. Look around

- **Flags**: `new-greeting`, which the devices' firmware declares, is on for the device `linux-1` and for the group `lab`. `faster-sync` and `low-power-radio` are flags no device has yet.
- **Devices**: `linux-1`, `linux-2` and `linux-3` are the [Linux sample](../samples/linux/serial/README.md), a real program with the IoF agent in it, each reaching the server through the [serial connector](../connectors/serial/README.md). Each has confirmed the flag it runs, or reports it off.
- **Groups**: `lab` holds `linux-2`.

Turn `new-greeting` on for every device, and within a few seconds `linux-3` confirms it too. The [quickstart](quickstart.md) shows what a device does with a flag, in a terminal: how it reverts a flag that fails, and how a schedule rolls one out.

## Stop it

Press Ctrl-C in the terminal that runs it. Everything it made is gone.

## Other ports

Where 8080 or 5556 is taken, choose others with `IOF_TRY_PORT` and `IOF_TRY_DEX_PORT`, and publish each as itself:

```sh
docker run --rm -e IOF_TRY_PORT=9080 -e IOF_TRY_DEX_PORT=9556 \
  -p 127.0.0.1:9080:9080 -p 127.0.0.1:9556:9556 ghcr.io/noahdgrant/iof-try
```

## How it works

[`samples/try-it`](../samples/try-it/README.md) holds what the image runs and its Dex configuration, and the `try` stage of the [Dockerfile](../Dockerfile) builds it. The server is the released `iof-server` with two settings a production install leaves off: `insecure_http`, and `not_for_production`, which puts the line in its log and the banner on its pages. It accepts Dex's `http://` issuer only because both are set and the issuer is on a loopback address ([server design](../design/server.md#configuration)).
