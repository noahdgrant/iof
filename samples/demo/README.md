# Demo image: IoF's web UI, sample flags and simulated devices

What the [demo guide](../../docs/demo.md) runs, and the `demo` stage of the [Dockerfile](../../Dockerfile) builds. One container holds `iof-server` with its web UI and the [rollout schedules plugin](../../docs/plugins.md), [Dex](https://dexidp.io) as the identity provider you sign in with, copies of the [Linux sample](../linux/serial/README.md) as simulated devices, as [`devices.txt`](devices.txt) lists them, on several firmware versions and hardware revisions, and the [serial connector](../../connectors/serial/README.md) for each. It is for trying IoF only: each start makes new keys, secrets, a new database and new devices, and keeps none of them.

| File | What it is |
|---|---|
| [`start.sh`](start.sh) | What the container runs: it makes a signing key and a client secret, starts Dex and the server, signs the guide's user in once and makes them a system admin, installs the plugin off, defines the device field `region` and the flag field `owner-team`, starts the devices and creates the sample flags, all with the `iof` tool |
| [`devices.txt`](devices.txt) | The simulated devices, each with its firmware version, hardware revision and region, which `start.sh` starts and `scripts/check.sh demo` finds |
| [`dex.yaml`](dex.yaml) | Dex's configuration, with the one user, `you@example.com`, password `try-iof` |
| [`sign-in.py`](sign-in.py) | Signs in through Dex as a browser does, and prints what the web UI's session says of the person |
| [`../quickstart/simulated.sh`](../quickstart/simulated.sh) | What it shares with the quickstart: the key, the server and the simulated devices |

Build it from a checkout and run it:

```sh
docker build --target demo -t iof-demo .
docker run --rm -p 127.0.0.1:8080:8080 -p 127.0.0.1:5556:5556 iof-demo
```

The container's output is the server's log; each device's is `/tmp/iof/<device>.log` inside it, and `docker exec <container> iof ...` runs the `iof` tool with the operator key the start made. The container stops when the server, Dex, a device or a connector does. `scripts/check.sh demo` builds it and checks what the guide says.
