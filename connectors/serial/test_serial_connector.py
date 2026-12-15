"""Tests of the connector, with a device on a pty at one side and a fake IoF at the other
(the network boundary)."""

import base64
import json
import os
import pty
import queue
import select
import threading
import unittest
from unittest import mock

import serial_connector as sc
from test_connector import FakeIoF, Stderr, KEY, WAIT_S

# The frames connectors/serial/README.md defines; agent/core/test/serial_frame_test.c
# uses the same bytes.
CHECKIN_5 = bytes.fromhex("7e020500008258")
REPORT_5_AB = bytes.fromhex("7e030500026162f938")
SET_1_ESCAPED = bytes.fromhex("7e820100027d5e7d5d112d")


def flag_set_answer(flag_set):
    return 200, json.dumps({"flag_set": base64.b64encode(flag_set).decode()}).encode()


class Port:
    """The master end of a pty, whose slave end a connector reads."""

    def __init__(self, test, iof_url, max_payload=1024, fields=sc.device_fields):
        self.master, slave = pty.openpty()
        test.addCleanup(os.close, self.master)
        test.addCleanup(os.close, slave)
        self.serial = sc.SerialConnector(iof_url, KEY, 10, 40, 5000, max_payload, fields)
        test.addCleanup(self.serial.stop)
        self.serial.add_port(sc.open_port(os.ttyname(slave), 115200))
        self.frames = queue.Queue()
        decoder = sc.Decoder(0xFFFF)

        stopped, stop = os.pipe()

        def read():
            while True:
                if stopped in select.select([self.master, stopped], [], [])[0]:
                    return
                try:
                    data = os.read(self.master, 4096)
                except OSError:
                    return
                for frame in decoder.feed(data):
                    self.frames.put(frame)

        self.reader = threading.Thread(target=read, daemon=True)
        self.reader.start()

        # Cleanups run last first, so this one ends the reader before the master closes.
        # Closing the master alone leaves the reader running, and its next read takes
        # from whatever has the same descriptor number by then, such as the next test's pty.
        def stop_reading():
            os.close(stop)
            self.reader.join()
            os.close(stopped)

        test.addCleanup(stop_reading)

    def write(self, data):
        os.write(self.master, data)

    def frame(self):
        return self.frames.get(timeout=WAIT_S)

    def hello(self, device_id="dev-1"):
        self.write(sc.encode(sc.HELLO, 1, device_id.encode()))
        self.assert_ack(1)

    def assert_ack(self, number):
        self.assertion.assertEqual(self.frame(), (sc.ACK, number, b""))


class Framing(unittest.TestCase):
    def test_encodes_a_frame(self):
        self.assertEqual(sc.encode(sc.REPORT, 5, b"ab"), REPORT_5_AB)

    def test_encodes_an_empty_frame(self):
        self.assertEqual(sc.encode(sc.CHECKIN, 5), CHECKIN_5)

    def test_escapes_delimiter_and_escape_bytes(self):
        self.assertEqual(sc.encode(sc.SET, 1, b"\x7e\x7d"), SET_1_ESCAPED)

    def test_crc_of_the_check_string(self):
        self.assertEqual(sc.crc16(b"123456789"), 0x29B1)

    def test_decodes_what_it_encodes_even_a_byte_at_a_time(self):
        decoder = sc.Decoder(16)
        frames = []
        for byte in sc.encode(sc.SET, 7, b"\x7e\x00\x7d\xff"):
            frames += decoder.feed(bytes([byte]))
        self.assertEqual(frames, [(sc.SET, 7, b"\x7e\x00\x7d\xff")])

    def test_drops_a_damaged_frame_and_takes_the_next(self):
        damaged = bytearray(sc.encode(sc.REPORT, 1, b"xyz"))
        damaged[5] ^= 1
        frames = sc.Decoder(16).feed(bytes(damaged) + sc.encode(sc.REPORT, 2, b"xyz"))
        self.assertEqual(frames, [(sc.REPORT, 2, b"xyz")])

    def test_drops_a_frame_longer_than_it_takes(self):
        frames = sc.Decoder(4).feed(sc.encode(sc.REPORT, 1, b"0123456789") + sc.encode(sc.REPORT, 2, b"ab"))
        self.assertEqual(frames, [(sc.REPORT, 2, b"ab")])

    def test_a_delimiter_inside_a_frame_starts_the_next(self):
        frames = sc.Decoder(16).feed(b"\x7e\x03\x01\x00\x05a" + sc.encode(sc.REPORT, 2, b"ok"))
        self.assertEqual(frames, [(sc.REPORT, 2, b"ok")])

    def test_ignores_noise_between_frames(self):
        self.assertEqual(sc.Decoder(16).feed(b"\x00\xff\x7d" + sc.encode(sc.CHECKIN, 3)),
                         [(sc.CHECKIN, 3, b"")])


class Teardown(unittest.TestCase):
    def test_a_ports_reader_has_stopped_once_its_test_is_cleaned_up(self):
        port = Port(self, "http://127.0.0.1")
        self.doCleanups()
        self.assertFalse(port.reader.is_alive())


class Link(unittest.TestCase):
    def setUp(self):
        self.iof = FakeIoF([])

    def port(self, answers, **kwargs):
        for answer in answers:
            self.iof.answers.put(answer)
        port = Port(self, self.iof.url, **kwargs)
        port.assertion = self
        return port

    def test_hello_is_acked_with_its_number(self):
        port = self.port([])
        port.write(sc.encode(sc.HELLO, 9, b"dev-1"))
        self.assertEqual(port.frame(), (sc.ACK, 9, b""))

    def test_a_check_in_calls_iof_with_no_report_and_is_acked(self):
        port = self.port([(200, b"{}")])
        port.hello("dev/1")
        port.write(sc.encode(sc.CHECKIN, 5))
        self.assertEqual(port.frame(), (sc.ACK, 5, b""))
        request = self.iof.next_request()
        self.assertEqual(request["path"], "/connector/v1/devices/dev%2F1/check-ins")
        self.assertEqual(request["authorization"], f"Bearer {KEY}")
        self.assertEqual(request["body"], {})

    def test_a_report_goes_to_iof_as_base64_and_the_set_comes_back(self):
        port = self.port([flag_set_answer(b"\x7e\x01set")])
        port.hello()
        port.write(sc.encode(sc.REPORT, 6, b"\x00report\xff"))
        self.assertEqual(port.frame(), (sc.ACK, 6, b""))
        self.assertEqual(self.iof.next_request()["body"],
                         {"report": base64.b64encode(b"\x00report\xff").decode()})
        self.assertEqual(port.frame(), (sc.SET, 0, b"\x7e\x01set"))

    def test_without_the_integrators_fields_the_call_has_no_fields(self):
        self.assertIsNone(sc.device_fields("dev-1"))
        port = self.port([(200, b"{}")])
        port.hello()
        port.write(sc.encode(sc.CHECKIN, 2))
        self.assertEqual(self.iof.next_request()["body"], {})

    def test_the_fields_the_integrator_returns_go_with_the_call(self):
        port = self.port([(200, b"{}")], fields=lambda device_id: {"site": device_id + "-site"})
        port.hello("dev-1")
        port.write(sc.encode(sc.REPORT, 2, b"ab"))
        self.assertEqual(self.iof.next_request()["body"],
                         {"report": "YWI=", "fields": {"site": "dev-1-site"}})

    def test_a_refusal_comes_back_as_refused(self):
        port = self.port([(400, b'{"error": "bad"}')])
        port.hello()
        port.write(sc.encode(sc.REPORT, 2, b"report"))
        self.assertEqual(port.frame(), (sc.ACK, 2, b""))
        self.assertEqual(port.frame(), (sc.REFUSED, 0, b""))

    def test_a_busy_iof_is_retried_until_it_answers(self):
        port = self.port([(503, b""), flag_set_answer(b"set")])
        port.hello()
        port.write(sc.encode(sc.CHECKIN, 3))
        self.assertEqual(port.frame(), (sc.ACK, 3, b""))
        self.assertEqual(port.frame(), (sc.SET, 0, b"set"))

    def test_a_frame_before_hello_gets_no_ack(self):
        port = self.port([])
        port.write(sc.encode(sc.CHECKIN, 1))
        port.hello()
        # The first frame the device hears is the ACK of HELLO, so the check-in got none.
        self.assertTrue(port.frames.empty())

    def test_a_hello_with_a_bad_device_id_gets_no_ack(self):
        port = self.port([])
        for bad in (b"", b".", b"..", b"\xff\xfe"):
            port.write(sc.encode(sc.HELLO, 1, bad))
        port.hello()
        self.assertTrue(port.frames.empty())

    def test_a_check_in_with_a_payload_and_an_empty_report_are_ignored(self):
        port = self.port([])
        port.hello()
        port.write(sc.encode(sc.CHECKIN, 2, b"x"))
        port.write(sc.encode(sc.REPORT, 3))
        port.write(sc.encode(sc.HELLO, 4, b"dev-1"))
        self.assertEqual(port.frame(), (sc.ACK, 4, b""))

    def test_a_check_in_the_connector_cannot_take_gets_no_ack(self):
        port = self.port([])
        port.hello()
        with mock.patch.object(port.serial.connector, "check_in", return_value=False):
            port.write(sc.encode(sc.CHECKIN, 2))
            port.write(sc.encode(sc.HELLO, 3, b"dev-1"))
            self.assertEqual(port.frame(), (sc.ACK, 3, b""))

    def test_a_report_longer_than_the_limit_is_dropped(self):
        port = self.port([], max_payload=8)
        port.hello()
        port.write(sc.encode(sc.REPORT, 2, b"0123456789"))
        port.write(sc.encode(sc.HELLO, 3, b"dev-1"))
        self.assertEqual(port.frame(), (sc.ACK, 3, b""))

    def test_a_set_goes_to_the_port_the_device_said_hello_on(self):
        first = self.port([])
        second = self.port([flag_set_answer(b"set")])
        first.hello("dev-1")
        second.hello("dev-2")
        second.write(sc.encode(sc.CHECKIN, 4))
        self.assertEqual(second.frame(), (sc.ACK, 4, b""))
        self.assertEqual(second.frame(), (sc.SET, 0, b"set"))
        self.assertTrue(first.frames.empty())


class Main(unittest.TestCase):
    def run_main(self, arguments, key=KEY):
        env = {"IOF_CONNECTOR_KEY": key} if key is not None else {}
        err = Stderr()
        with mock.patch.dict(os.environ, env, clear=True), mock.patch("sys.stderr", err):
            with self.assertRaises(SystemExit) as raised:
                sc.main(arguments)
        return raised.exception.code, err.getvalue()

    BASE = ["--baud", "115200", "--iof-url", "http://x", "--retry-ms", "1",
            "--retry-max-ms", "2", "--timeout-ms", "3", "--max-payload-bytes", "64"]

    def test_a_missing_key_exits_2(self):
        code, message = self.run_main(["--port", "/dev/null"] + self.BASE, key=None)
        self.assertEqual(code, 2)
        self.assertIn("IOF_CONNECTOR_KEY is not set", message)

    def test_a_key_with_a_space_exits_2_without_printing_it(self):
        code, message = self.run_main(["--port", "/dev/null"] + self.BASE, key="a b")
        self.assertEqual(code, 2)
        self.assertNotIn("a b", message)

    def test_a_port_that_cannot_be_opened_exits_2(self):
        code, message = self.run_main(["--port", "/nonexistent"] + self.BASE)
        self.assertEqual(code, 2)
        self.assertIn("cannot open /nonexistent", message)

    def test_a_baud_rate_the_system_lacks_exits_2(self):
        arguments = ["--port", "/dev/ptmx"] + self.BASE
        arguments[arguments.index("115200")] = "12345"
        code, message = self.run_main(arguments)
        self.assertEqual(code, 2)
        self.assertIn("12345 is not a baud rate", message)

    def test_a_payload_limit_over_a_frame_exits_2(self):
        arguments = ["--port", "/dev/null"] + self.BASE
        arguments[-1] = "65536"
        code, message = self.run_main(arguments)
        self.assertEqual(code, 2)
        self.assertIn("65535", message)

    def test_every_option_is_required(self):
        code, _ = self.run_main(["--port", "/dev/null"])
        self.assertEqual(code, 2)


if __name__ == "__main__":
    unittest.main()
