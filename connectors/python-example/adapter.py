#!/usr/bin/env python3
"""The adapter the connector conformance suite drives (connectors/conformance/README.md).

It runs the device server and connector from iof_connector.py on a free local port, and
simulates each device as a TCP client speaking the line protocol in README.md.
"""

import json
import queue
import socket
import sys
import threading

import iof_connector

# How long the simulated device waits for the device server to answer one of its lines.
ACK_TIMEOUT_S = 10
# How long the connector waits before calling IoF again, and for one answer. The suite's
# time limit covers two retries.
RETRY_MS = 100
RETRY_MAX_MS = 400
TIMEOUT_MS = 5000
MAX_LINE_BYTES = 1 << 20


class Device:
    """A simulated device with one connection to the device server."""

    def __init__(self, address, device_id):
        self._socket = socket.create_connection(address)
        self._lines = self._socket.makefile("rb")
        self._acks = queue.Queue()
        self.messages = queue.Queue()
        threading.Thread(target=self._read, daemon=True).start()
        self.say(f"HELLO {device_id}")

    def _read(self):
        for line in self._lines:
            text = line.decode().rstrip("\r\n")
            command, _, argument = text.partition(" ")
            if command == "SET":
                self.messages.put(("set", argument))
            elif command == "REFUSED":
                self.messages.put(("refusal", None))
            else:
                self._acks.put(text)

    def say(self, line):
        """Sends a line and waits for the device server to take it."""
        self._socket.sendall(line.encode() + b"\n")
        try:
            answer = self._acks.get(timeout=ACK_TIMEOUT_S)
        except queue.Empty:
            raise RuntimeError("the device server did not answer the device") from None
        if answer != "OK":
            raise RuntimeError(f"the device server answered {answer!r}")


class Adapter:
    def __init__(self):
        self._server = None
        self._devices = {}

    def start(self, request):
        self._server = iof_connector.serve(
            ("127.0.0.1", 0), request["iof_url"], request["connector_key"],
            RETRY_MS, RETRY_MAX_MS, TIMEOUT_MS, MAX_LINE_BYTES,
        )
        threading.Thread(target=self._server.serve_forever, daemon=True).start()
        return {}

    def _device(self, device_id):
        if device_id not in self._devices:
            self._devices[device_id] = Device(self._server.server_address, device_id)
        return self._devices[device_id]

    def device_send(self, request):
        device = self._device(request["device_id"])
        report = request.get("report")
        device.say("CHECKIN" if report is None else f"REPORT {bytes.fromhex(report).hex()}")
        return {}

    def device_receive(self, request):
        device = self._device(request["device_id"])
        try:
            kind, flag_set = device.messages.get(timeout=request["timeout_ms"] / 1000)
        except queue.Empty:
            return {"received": "nothing"}
        if kind == "set":
            return {"received": "set", "flag_set": flag_set}
        return {"received": "refusal"}

    def stop(self, request):
        if self._server is not None:
            self._server.shutdown()
            self._server.server_close()
        return {}


def main():
    adapter = Adapter()
    for line in sys.stdin:
        request = json.loads(line)
        op = request.get("op")
        reply = {"id": request.get("id")}
        try:
            handler = {
                "start": adapter.start,
                "device_send": adapter.device_send,
                "device_receive": adapter.device_receive,
                "stop": adapter.stop,
            }.get(op)
            if handler is None:
                raise RuntimeError(f"unknown op {op!r}")
            reply.update(ok=True, **handler(request))
        except Exception as error:  # Every failure goes back to the suite as a reply.
            reply.update(ok=False, error=str(error))
        print(json.dumps(reply), flush=True)
        if op == "stop":
            return 0
    return 0


if __name__ == "__main__":
    sys.exit(main())
