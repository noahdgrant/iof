#!/usr/bin/env python3
"""A relay between the device's serial link and the connector, for the serial end-to-end
test (scripts/test-end-to-end-serial.sh).

Usage: serial-relay.py <device pty> <frame number> <drop|corrupt>

It opens the device's pseudo terminal, makes one of its own, prints "listening <path>" and
passes bytes both ways one frame at a time. Frames are numbered from 1 across both
directions. Frame number 0 touches none. The one frame with the given number is dropped, or
passed with one bit changed, so its CRC fails, and the relay says so. Every frame it passes
is logged as "relay: #<n> <direction> <type>", which the test counts.
"""

import os
import pty
import sys
import threading

sys.path.insert(0, os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", "..",
                                "connectors", "serial-example"))
import serial_connector as sc  # noqa: E402

lock = threading.Lock()
count = 0


class Direction:
    def __init__(self, name, source, sink, victim, mode):
        self._name, self._source, self._sink = name, source, sink
        self._victim, self._mode = victim, mode
        self._decoder = sc.Decoder(0xFFFF)
        self._raw = bytearray()

    def run(self):
        while True:
            try:
                data = os.read(self._source, 4096)
            except OSError:
                return
            if not data:
                return
            for byte in data:
                self._byte(byte)

    def _byte(self, byte):
        if byte == sc.DELIMITER:
            # What came before never became a frame; it goes through as it is.
            self._send(bytes(self._raw))
            self._raw = bytearray()
        self._raw.append(byte)
        for frame_type, _, _ in self._decoder.feed(bytes([byte])):
            self._frame(frame_type)
            self._raw = bytearray()

    def _frame(self, frame_type):
        global count
        with lock:
            count += 1
            number = count
        raw = bytes(self._raw)
        note = ""
        if number == self._victim:
            if self._mode == "drop":
                raw, note = b"", " DROPPED"
            else:
                changed = bytearray(raw)
                for bit in (0x01, 0x02, 0x04):
                    candidate = changed[-1] ^ bit
                    if changed[-1] != sc.ESCAPE and candidate not in (sc.DELIMITER, sc.ESCAPE):
                        changed[-1] = candidate
                        break
                raw, note = bytes(changed), " CORRUPTED"
        print(f"relay: #{number} {self._name} {frame_type:#04x}{note}", flush=True)
        self._send(raw)

    def _send(self, data):
        try:
            while data:
                data = data[os.write(self._sink, data):]
        except OSError:
            pass


def main():
    device_path, victim, mode = sys.argv[1], int(sys.argv[2]), sys.argv[3]
    device = sc.open_port(device_path, 115200)
    master, slave = pty.openpty()
    sc.open_port(os.ttyname(slave), 115200)  # raw, and left open so the pty stays up
    threads = [
        threading.Thread(target=Direction("up", device, master, victim, mode).run, daemon=True),
        threading.Thread(target=Direction("down", master, device, victim, mode).run, daemon=True),
    ]
    for thread in threads:
        thread.start()
    print(f"listening {os.ttyname(slave)}", flush=True)
    for thread in threads:
        thread.join()


if __name__ == "__main__":
    main()
