# Try-it image: IoF's web UI, sample flags and simulated devices

What the [try-it guide](../../docs/try-it.md) runs, and the `try` stage of the [Dockerfile](../../Dockerfile) builds. One container holds `iof-server` with its web UI, [Dex](https://dexidp.io) as the identity provider you sign in with, three copies of the [Linux sample](../linux/serial/README.md) as simulated devices, and the [serial connector](../../connectors/serial/README.md) for each. It is for trying IoF only: each start makes new keys, secrets, a new database and new devices, and keeps none of them.

| File | What it is |
|---|---|
| [`start.sh`](start.sh) | What the container runs: it makes a signing key and a client secret, starts Dex and the server, signs the guide's user in once and makes them an install admin, starts the devices and creates the sample flags |
| [`dex.yaml`](dex.yaml) | Dex's configuration, with the one user, `you@example.com`, password `try-iof` |
| [`sign-in.py`](sign-in.py) | Signs in through Dex as a browser does, and prints what the web UI's session says of the person |
| [`../quickstart/simulated.sh`](../quickstart/simulated.sh) | What it shares with the quickstart: the key, the server and the simulated devices |

Build it from a checkout and run it:

```sh
docker build --target try -t iof-try .
docker run --rm -p 127.0.0.1:8080:8080 -p 127.0.0.1:5556:5556 iof-try
```

The container's output is the server's log; each device's is `/tmp/iof/<device>.log` inside it, and `docker exec <container> iof ...` runs the `iof` tool with the operator key the start made. The container stops when the server, Dex, a device or a connector does. `scripts/check.sh try-it` builds it and checks what the guide says.
