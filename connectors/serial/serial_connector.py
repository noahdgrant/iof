#!/usr/bin/env python3
"""A connector for devices on a serial link, with only the Python standard library.

It reads framed messages from each serial port it is given, calls IoF's check-in call for
each check-in and each report through the Connector of the TCP connector, and
writes back the flag set IoF answers. README.md defines the frames.
"""

import argparse
import os
import sys
import termios
import threading

sys.path.insert(0, os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", "tcp"))
from iof_connector import Connector, log  # noqa: E402

DELIMITER = 0x7E
ESCAPE = 0x7D
OVERHEAD = 6

# Device to connector.
HELLO, CHECKIN, REPORT = 0x01, 0x02, 0x03
# Connector to device.
ACK, SET, REFUSED = 0x81, 0x82, 0x83


def device_fields(device_id):
    """Returns what your systems know about the device and the device does not, as a dict
    of field name to text, or None when you can't find them out. Write it here, or pass
    your own to SerialConnector. Until you write it, it returns None, and the connector
    sends no fields. device_fields() in the TCP connector says the rest.
    """
    return None


def crc16(data):
    """CRC-16/CCITT-FALSE."""
    crc = 0xFFFF
    for byte in data:
        crc ^= byte << 8
        for _ in range(8):
            crc = ((crc << 1) ^ 0x1021) & 0xFFFF if crc & 0x8000 else (crc << 1) & 0xFFFF
    return crc


def encode(frame_type, number, payload=b""):
    body = bytes([frame_type, number]) + len(payload).to_bytes(2, "big") + payload
    body += crc16(body).to_bytes(2, "big")
    out = bytearray([DELIMITER])
    for byte in body:
        if byte in (DELIMITER, ESCAPE):
            out += bytes([ESCAPE, byte ^ 0x20])
        else:
            out.append(byte)
    return bytes(out)


class Decoder:
    """Turns received bytes into frames, `(type, number, payload)`. A frame with a wrong
    CRC or longer than `max_payload` is dropped, and the decoder finds the next one."""

    def __init__(self, max_payload):
        self._max = max_payload
        self._hunting = True
        self._escaped = False
        self._body = bytearray()

    def feed(self, data):
        frames = []
        for byte in data:
            frame = self._push(byte)
            if frame is not None:
                frames.append(frame)
        return frames

    def _push(self, byte):
        if byte == DELIMITER:
            self._hunting, self._escaped, self._body = False, False, bytearray()
            return None
        if self._hunting:
            return None
        if self._escaped:
            byte ^= 0x20
            self._escaped = False
        elif byte == ESCAPE:
            self._escaped = True
            return None
        self._body.append(byte)
        if len(self._body) < 4:
            return None
        length = int.from_bytes(self._body[2:4], "big")
        if length > self._max:
            self._hunting = True
            return None
        if len(self._body) < length + OVERHEAD:
            return None
        self._hunting = True
        body = bytes(self._body)
        if crc16(body[:-2]) != int.from_bytes(body[-2:], "big"):
            return None
        return body[0], body[1], body[4:-2]


def open_port(path, baud):
    """Opens a serial port, or a pty, raw at `baud`."""
    fd = os.open(path, os.O_RDWR | os.O_NOCTTY)
    try:
        attributes = termios.tcgetattr(fd)
        speed = getattr(termios, f"B{baud}", None)
        if speed is None:
            raise ValueError(f"{baud} is not a baud rate this system has")
        attributes[0] = 0  # iflag
        attributes[1] = 0  # oflag
        attributes[2] = termios.CS8 | termios.CREAD | termios.CLOCAL  # cflag
        attributes[3] = 0  # lflag
        attributes[4] = attributes[5] = speed
        attributes[6][termios.VMIN] = 1
        attributes[6][termios.VTIME] = 0
        termios.tcsetattr(fd, termios.TCSANOW, attributes)
    except BaseException:
        os.close(fd)
        raise
    return fd


class Link:
    """One serial port, with one device on it."""

    def __init__(self, fd, connector, registry, max_payload):
        self._fd = fd
        self._connector = connector
        self._registry = registry
        self._decoder = Decoder(max_payload)
        self._write_lock = threading.Lock()
        self.device_id = None

    def send(self, frame_type, number=0, payload=b""):
        with self._write_lock:
            self._write(encode(frame_type, number, payload))

    def _write(self, data):
        try:
            while data:
                data = data[os.write(self._fd, data):]
        except OSError as error:
            # The device's next check-in fetches the set again.
            log(f"device {self.device_id!r}: cannot write to the port ({error})")

    def run(self):
        """Reads until the port closes."""
        while True:
            try:
                data = os.read(self._fd, 4096)
            except OSError:
                return
            if not data:
                return
            for frame in self._decoder.feed(data):
                self._handle(*frame)

    def _handle(self, frame_type, number, payload):
        if frame_type == HELLO:
            try:
                device_id = payload.decode("utf-8")
            except UnicodeDecodeError:
                device_id = ""
            if device_id in ("", ".", ".."):
                log("a HELLO whose device ID is empty, '.', '..' or not UTF-8 was ignored")
                return
            self.device_id = device_id
            self._registry.attach(device_id, self)
            self.send(ACK, number)
        elif self.device_id is None:
            # Without a HELLO the device is unnamed; its missing ACK makes it say HELLO.
            log("a frame before HELLO was ignored")
        elif frame_type == CHECKIN and not payload:
            self._check_in(number, None)
        elif frame_type == REPORT and payload:
            self._check_in(number, payload)
        else:
            log(f"device {self.device_id!r}: a frame of type {frame_type:#x} was ignored")

    def _check_in(self, number, report):
        # The lock is held until the ACK is written, so a SET for this check-in cannot
        # reach the device before the ACK that acknowledges it.
        with self._write_lock:
            if self._connector.check_in(self.device_id, report):
                self._write(encode(ACK, number))


class Registry:
    """Which link a device is on: the latest one that said HELLO for it."""

    def __init__(self):
        self._lock = threading.Lock()
        self._links = {}

    def attach(self, device_id, link):
        with self._lock:
            self._links[device_id] = link

    def deliver(self, device_id, kind, flag_set):
        with self._lock:
            link = self._links.get(device_id)
        if link is None:
            return
        if kind == "set":
            link.send(SET, 0, flag_set)
        else:
            link.send(REFUSED)


class SerialConnector:
    """The connector and the links it reads. Add each open port with add_port."""

    def __init__(self, iof_url, connector_key, retry_ms, retry_max_ms, timeout_ms, max_payload,
                 fields=device_fields):
        self._registry = Registry()
        self._max_payload = max_payload
        self.connector = Connector(
            iof_url, connector_key, retry_ms / 1000, retry_max_ms / 1000, timeout_ms / 1000,
            self._registry.deliver, fields,
        )
        self.threads = []

    def add_port(self, fd):
        """Reads the device on the open, raw port `fd` until the port closes."""
        link = Link(fd, self.connector, self._registry, self._max_payload)
        thread = threading.Thread(target=link.run, daemon=True)
        thread.start()
        self.threads.append(thread)

    def stop(self):
        self.connector.stop()


def _positive(text):
    if not text.isdigit() or int(text) == 0:
        raise argparse.ArgumentTypeError(f"{text!r} is not a whole number above 0")
    return int(text)


def main(argv=None):
    parser = argparse.ArgumentParser(
        description="A connector for devices on serial ports. The connector key comes from "
        "the IOF_CONNECTOR_KEY environment variable."
    )
    parser.add_argument("--port", action="append", required=True, metavar="PATH",
                        help="a serial port with one device on it; give it once for each")
    parser.add_argument("--baud", type=_positive, required=True, help="the ports' baud rate")
    parser.add_argument("--iof-url", required=True, help="IoF's base URL, such as https://iof.example")
    parser.add_argument("--retry-ms", type=_positive, required=True,
                        help="how long to wait before calling IoF again after 429, 5xx or no "
                        "answer; each wait doubles, up to --retry-max-ms")
    parser.add_argument("--retry-max-ms", type=_positive, required=True,
                        help="the longest wait between calls for one report")
    parser.add_argument("--timeout-ms", type=_positive, required=True,
                        help="how long to wait for IoF to answer one call")
    parser.add_argument("--max-payload-bytes", type=_positive, required=True,
                        help="the longest report a device may send; a longer frame is dropped")
    arguments = parser.parse_args(argv)
    if arguments.max_payload_bytes > 0xFFFF:
        parser.error("--max-payload-bytes may not pass 65535, the most a frame can carry")
    key = os.environ.get("IOF_CONNECTOR_KEY")
    if not key:
        parser.error("IOF_CONNECTOR_KEY is not set")
    # http.client puts an illegal header value, key and all, in its error message,
    # which the connector would log. Refuse such a key here without echoing it.
    if not all("!" <= character <= "~" for character in key):
        parser.error("IOF_CONNECTOR_KEY may hold only printable ASCII without spaces")
    fds = []
    try:
        for path in arguments.port:
            try:
                fds.append(open_port(path, arguments.baud))
            except (OSError, ValueError) as error:
                parser.exit(2, f"{parser.prog}: cannot open {path}: {error}\n")
    except BaseException:
        for fd in fds:
            os.close(fd)
        raise
    serial = SerialConnector(
        arguments.iof_url, key, arguments.retry_ms, arguments.retry_max_ms,
        arguments.timeout_ms, arguments.max_payload_bytes,
    )
    for fd in fds:
        serial.add_port(fd)
    log(f"serving {len(fds)} port(s)")
    try:
        for thread in serial.threads:
            thread.join()
    except KeyboardInterrupt:
        pass
    finally:
        serial.stop()
    return 0


if __name__ == "__main__":
    sys.exit(main())
