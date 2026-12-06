#!/usr/bin/env python3
"""The adapter the connector conformance suite drives (connectors/conformance/README.md).

It runs the connector from serial_connector.py and simulates each device as the other end
of a pty pair, speaking the frames README.md defines.
"""

import json
import os
import pty
import queue
import sys
import threading

import serial_connector as sc

# How long the simulated device waits for the connector to ACK one of its frames.
ACK_TIMEOUT_S = 10
# How long the connector waits before calling IoF again, and for one answer. The suite's
# time limit covers two retries.
RETRY_MS = 100
RETRY_MAX_MS = 400
TIMEOUT_MS = 5000
MAX_PAYLOAD = 0xFFFF


class Device:
    """A simulated device: the master end of a pty whose slave end the connector reads."""

    def __init__(self, serial, device_id):
        self._master, slave = pty.openpty()
        # The slave end stays open here, so the pty outlives the connector's open of it.
        self._slave = slave
        serial.add_port(sc.open_port(os.ttyname(slave), 115200))
        self._decoder = sc.Decoder(0xFFFF)
        self._acks = queue.Queue()
        self.messages = queue.Queue()
        self._number = 0
        threading.Thread(target=self._read, daemon=True).start()
        self.say(sc.HELLO, device_id.encode())

    def _read(self):
        while True:
            try:
                data = os.read(self._master, 4096)
            except OSError:
                return
            for frame_type, number, payload in self._decoder.feed(data):
                if frame_type == sc.ACK:
                    self._acks.put(number)
                elif frame_type == sc.SET:
                    self.messages.put(("set", payload.hex()))
                elif frame_type == sc.REFUSED:
                    self.messages.put(("refusal", None))

    def say(self, frame_type, payload=b""):
        """Sends a frame and waits for the connector's ACK of it."""
        self._number = (self._number + 1) % 256
        os.write(self._master, sc.encode(frame_type, self._number, payload))
        try:
            number = self._acks.get(timeout=ACK_TIMEOUT_S)
        except queue.Empty:
            raise RuntimeError("the connector did not ACK the device's frame") from None
        if number != self._number:
            raise RuntimeError(f"the connector ACKed frame {number}, not {self._number}")

    def close(self):
        os.close(self._master)
        os.close(self._slave)


class Adapter:
    def __init__(self):
        self._serial = None
        self._devices = {}

    def start(self, request):
        self._serial = sc.SerialConnector(
            request["iof_url"], request["connector_key"], RETRY_MS, RETRY_MAX_MS,
            TIMEOUT_MS, MAX_PAYLOAD,
        )
        return {}

    def _device(self, device_id):
        if device_id not in self._devices:
            self._devices[device_id] = Device(self._serial, device_id)
        return self._devices[device_id]

    def device_send(self, request):
        device = self._device(request["device_id"])
        report = request.get("report")
        if report is None:
            device.say(sc.CHECKIN)
        else:
            device.say(sc.REPORT, bytes.fromhex(report))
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
        if self._serial is not None:
            self._serial.stop()
        for device in self._devices.values():
            device.close()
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
