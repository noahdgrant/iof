# Quickstart: IoF and a simulated device in one container

What the [quickstart guide](../../docs/quickstart.md) runs. One container holds `iof-server`, the [Linux sample](../linux/serial/README.md) as a simulated device, and the [serial connector](../../connectors/serial/README.md) between them, over a pseudo terminal. You turn the flag `new-greeting` on and watch the device change its greeting. It is for trying IoF only: each start makes new keys, a new database and a new device.

| File | What it is |
|---|---|
| [`compose.yaml`](compose.yaml) | The container, built from this checkout, which publishes no port. It is healthy once the device has checked in |
| [`start.sh`](start.sh) | What the container runs: it makes a signing key and the server's configuration, builds the Linux sample with that key's public half, then starts the server, the device and the connector |
| [`iof`](iof) | The `iof` tool inside the container, with the server's address and the operator key `start.sh` made |
| [`simulated.sh`](simulated.sh) | What `start.sh` shares with the [try-it image](../try-it/README.md): the key, the server and the simulated device |

## What you need

Docker with Compose, and this repository. Run every command from the repository's root.

## Run it

```sh
docker compose -f samples/quickstart/compose.yaml up --build --wait
```

The first run builds IoF from your checkout. The command returns once the device has checked in. In a second terminal, watch it print `greeting: hello`:

```sh
docker compose -f samples/quickstart/compose.yaml logs --follow
```

Back in the first, run `iof` inside the container, create the flag the device declares, and turn it on:

```sh
iof() { docker compose -f samples/quickstart/compose.yaml exec -T quickstart iof "$@"; }
iof flag new new-greeting
iof flag set new-greeting on
```

Within a few seconds the device prints `greeting: hello, this is the new greeting`, and `iof device show linux-1` reports the flag confirmed. The [guide](../../docs/quickstart.md) goes through each step.

Stop it with:

```sh
docker compose -f samples/quickstart/compose.yaml down
```

The server's log is `/tmp/iof/server.log` inside the container. The container stops when the server, the device or the connector does.
