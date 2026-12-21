# Demo image: IoF's web UI, sample flags and simulated devices

What the [demo guide](../../docs/demo.md) runs, and the `demo` stage of the [Dockerfile](../../Dockerfile) builds. One container holds `iof-server` with its web UI and the [rollout schedules plugin](../../docs/plugins.md), [Dex](https://dexidp.io) as the identity provider people sign in with, simulated devices on several firmware versions and hardware revisions, and the [serial connector](../../connectors/serial/README.md) for each. It is for trying IoF only: each start makes new keys, secrets, a new database and new devices, and keeps none of them.

| File | What it is |
|---|---|
| [`start.sh`](start.sh) | What the container runs: it makes a signing key and a client secret, starts Dex and the server, signs each person in once and gives them their level and team, turns the plugin on, defines the device field `region` and the flag field `risk`, creates the sample flags, starts the devices, and brings each flag to the state the guide describes, all with the `iof` tool |
| [`devices.txt`](devices.txt) | The simulated devices, each with its firmware version, hardware revision and region, and the trials it fails |
| [`people.txt`](people.txt) | The people who can sign in, each with their level and team |
| [`device`](device) | The simulated devices' program: the [Linux sample](../linux/serial/README.md)'s loop, with more flags and its own [behaviour](device/src/behaviour.c). It is built twice: firmware 2.1.0 also declares the flag of `flags-2.1.0` |
| [`dex.yaml`](dex.yaml) | Dex's configuration, to which `start.sh` adds the people |
| [`sign-in.py`](sign-in.py) | Signs in through Dex as a browser does, and prints what the web UI's session says of the person |
| [`../quickstart/simulated.sh`](../quickstart/simulated.sh) | What it shares with the quickstart: the key, the server and the simulated devices |

A device fails a flag's trial while `/tmp/iof/<device>.broken` in the container has a line for the flag, `<flag> <times>` or `<flag> always`: that many of its trials fail, and the next one passes. `start.sh` writes the lines from `devices.txt`. To see another flag revert, add a line before you turn the flag on. To mend `linux-22`, remove its file and retry the flag:

```sh
docker exec <container> rm /tmp/iof/linux-22.broken
docker exec <container> iof flag retry rapid-sync
```

Build it from a checkout and run it:

```sh
docker build --target demo -t iof-demo .
docker run --rm -p 127.0.0.1:8080:8080 -p 127.0.0.1:5556:5556 iof-demo
```

The container's output is the server's log; each device's is `/tmp/iof/<device>.log` inside it, and `docker exec <container> iof ...` runs the `iof` tool with the operator key the start made. The container stops when the server, Dex, a device or a connector does. `scripts/check.sh demo` builds it and checks what the guide says.
