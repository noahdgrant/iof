# The demo image's simulated device

The program the [demo image](../../demo/README.md) runs as each simulated device. It is the loop of the [Linux sample](../serial/README.md) with eight flags and a behaviour of its own. To start a program of your own, copy the Linux sample, not this one.

| File | What it is |
|---|---|
| [`src/behaviour.c`](src/behaviour.c) | What the flags change, and the end of each one's trial |
| [`flags/`](flags) | The flags every firmware version declares |
| [`flags-2.1.0/`](flags-2.1.0) | The flag that firmware 2.1.0 declares too |
| [`CMakeLists.txt`](CMakeLists.txt) | The build of both programs, `iof-demo-device` and `iof-demo-device-2.1.0` |

Build it from the repository's root, with what the Linux sample needs:

```sh
cmake -S samples/linux/demo -B build-linux-demo
cmake --build build-linux-demo
```

It takes the Linux sample's arguments. Its `--fail-file` holds a line for each flag that fails, `<flag> <times>` or `<flag> always`, and that many of the flag's trials fail on the device. `scripts/check.sh demo` runs it in the image.
