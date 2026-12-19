# Quickstart: IoF and a simulated device in one container

What the [quickstart guide](../../docs/quickstart.md) runs. One container holds `iof-server` with the [rollout schedules plugin](../../docs/plugins.md#rollout-schedules), the [Linux sample](../linux/serial/README.md) as three simulated devices, and the [serial connector](../../connectors/serial/README.md) between each and the server, over a pseudo terminal. You turn the flag `new-greeting` on and watch a device change its greeting, make one fail the flag's trial and turn it off by itself, and roll the flag out to all three by a schedule. It is for trying IoF only: each start makes new keys, a new database and new devices.

| File | What it is |
|---|---|
| [`compose.yaml`](compose.yaml) | The container, built from this checkout, which publishes no port. It is healthy once the devices have checked in |
| [`start.sh`](start.sh) | What the container runs: it makes a signing key and the server's configuration, builds the Linux sample with that key's public half, then starts the server with the plugin, grants the plugin the default project, and starts the devices and their connectors |
| [`iof`](iof) | The `iof` tool inside the container, with the server's address and the operator key `start.sh` made |
| [`simulated.sh`](simulated.sh) | What `start.sh` shares with the [try-it image](../try-it/README.md): the key, the server and the simulated devices. A device fails its flag's trial while `/tmp/iof/<device>.broken` exists |

## What you need

Docker with Compose, and this repository. Run every command from the repository's root.

## Run it

```sh
docker compose -f samples/quickstart/compose.yaml up --build --wait
```

The first run builds IoF and the plugin from your checkout. The command returns once the devices have checked in. In a second terminal, watch `linux-1` print `greeting: hello`:

```sh
docker compose -f samples/quickstart/compose.yaml logs --follow
```

Back in the first, run `iof` inside the container, create the flag the device declares, and turn it on:

```sh
iof() { docker compose -f samples/quickstart/compose.yaml exec -T quickstart iof "$@"; }
iof flag create new-greeting
iof flag set new-greeting on
```

Within a few seconds the device prints `greeting: hello, this is the new greeting`, and `iof device show linux-1` reports the flag confirmed. The [guide](../../docs/quickstart.md) goes on to a revert and a rollout, and through each step.

Stop it with:

```sh
docker compose -f samples/quickstart/compose.yaml down
```

The server's log is `/tmp/iof/server.log` inside the container, and `linux-2`'s and `linux-3`'s are `/tmp/iof/linux-2.log` and `/tmp/iof/linux-3.log`. The container stops when the server, a device or a connector does.
