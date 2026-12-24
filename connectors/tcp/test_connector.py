"""Tests of the device server and connector, with a device on the line protocol at one
side and a fake IoF at the other (the network boundary)."""

import http.server
import io
import json
import os
import queue
import re
import socket
import threading
import time
import unittest
from contextlib import redirect_stderr
from unittest import mock

import iof_connector

KEY = "iof_connector_test"
WAIT_S = 10


class FakeIoF(http.server.ThreadingHTTPServer):
    """Answers each request with the next of `answers`: (status, body bytes), (status,
    body bytes, headers), or None to close the connection without answering. A
    `Content-Length` in headers is sent as given, and the connection closes after the
    body, so a length longer than the body cuts the answer off mid-way. Records every
    request in `requests`."""

    def __init__(self, answers):
        self.answers = queue.Queue()
        for answer in answers:
            self.answers.put(answer)
        self.requests = queue.Queue()
        self.connections = []
        super().__init__(("127.0.0.1", 0), _FakeHandler)
        threading.Thread(target=self.serve_forever, daemon=True).start()

    @property
    def url(self):
        return f"http://127.0.0.1:{self.server_address[1]}"

    def next_request(self):
        return self.requests.get(timeout=WAIT_S)


class _FakeHandler(http.server.BaseHTTPRequestHandler):
    # Keeps each connection open for the next request, as IoF does.
    protocol_version = "HTTP/1.1"

    def setup(self):
        super().setup()
        self.server.connections.append(self.connection)

    def do_POST(self):
        body = self.rfile.read(int(self.headers["Content-Length"]))
        self.server.requests.put(
            {"path": self.path, "authorization": self.headers["Authorization"],
             "body": json.loads(body)}
        )
        self._answer()

    def do_GET(self):
        self.server.requests.put(
            {"path": self.path, "authorization": self.headers["Authorization"], "body": None}
        )
        self._answer()

    def _answer(self):
        answer = self.server.answers.get(timeout=WAIT_S)
        if answer is None:
            self.close_connection = True
            return
        status, payload, *headers = answer
        headers = headers[0] if headers else {}
        self.send_response(status)
        for name, value in headers.items():
            self.send_header(name, value)
        if "Content-Length" in headers:
            # A declared length the body does not reach: the connection drops mid-body.
            self.close_connection = True
        else:
            self.send_header("Content-Length", str(len(payload)))
        self.end_headers()
        self.wfile.write(payload)

    def log_message(self, *arguments):
        pass


class Stderr(io.StringIO):
    """Captures the log, and lets a test wait for a line instead of sleeping."""

    def __init__(self):
        super().__init__()
        self._written = threading.Condition()

    def write(self, text):
        with self._written:
            count = super().write(text)
            self._written.notify_all()
            return count

    def wait_for(self, text):
        with self._written:
            if not self._written.wait_for(lambda: text in self.getvalue(), timeout=WAIT_S):
                raise AssertionError(f"{text!r} was never logged")


class Device:
    def __init__(self, address):
        self.socket = socket.create_connection(address, timeout=WAIT_S)
        self.lines = self.socket.makefile("rb")

    def say(self, line):
        self.socket.sendall(line.encode() + b"\n")
        return self.hear()

    def hear(self):
        return self.lines.readline().decode().rstrip("\n")


class ConnectorTest(unittest.TestCase):
    def start(self, answers, max_line_bytes=4096, fields=iof_connector.device_fields):
        self.iof = FakeIoF(answers)
        self.addCleanup(self.iof.server_close)
        self.addCleanup(self.iof.shutdown)
        self.stderr = Stderr()
        stderr = redirect_stderr(self.stderr)
        stderr.__enter__()
        self.addCleanup(stderr.__exit__, None, None, None)
        server = iof_connector.serve(("127.0.0.1", 0), self.iof.url, KEY, 1, 4, WAIT_S * 1000, max_line_bytes,
                                     fields)
        threading.Thread(target=server.serve_forever, daemon=True).start()
        self.addCleanup(server.server_close)
        self.addCleanup(server.shutdown)
        self.address = server.server_address
        return server

    def device(self, device_id):
        device = Device(self.address)
        self.addCleanup(device.socket.close)
        self.assertEqual(device.say(f"HELLO {device_id}"), "OK")
        return device

    def test_report_goes_to_iof_unaltered_and_the_set_back_to_the_device(self):
        self.start([(200, b'{"flag_set": "0qBD"}')])
        device = self.device("dev/1 ü")
        self.assertEqual(device.say("REPORT A1FF00"), "OK")
        self.assertEqual(
            self.iof.next_request(),
            {"path": "/connector/v1/devices/dev%2F1%20%C3%BC/check-ins",
             "authorization": "Bearer iof_connector_test",
             "body": {"report": "of8A"}},
        )
        self.assertEqual(device.hear(), "SET d2a043")

    def test_check_in_without_a_report_sends_an_empty_body(self):
        self.start([(200, b"{}"), (200, b'{"flag_set": "AQ=="}')])
        device = self.device("d")
        self.assertEqual(device.say("CHECKIN"), "OK")
        self.assertEqual(self.iof.next_request()["body"], {})
        # 200 {} delivers nothing: the next line the device hears is the next answer's set.
        self.assertEqual(device.say("CHECKIN"), "OK")
        self.assertEqual(device.hear(), "SET 01")

    def test_without_the_integrators_fields_the_call_has_no_fields(self):
        self.assertIsNone(iof_connector.device_fields("d"))
        self.start([(200, b"{}")])
        device = self.device("d")
        device.say("REPORT 01")
        self.assertNotIn("fields", self.iof.next_request()["body"])

    def test_the_fields_the_integrator_returns_go_with_each_call(self):
        asked = []

        def fields(device_id):
            asked.append(device_id)
            return {"tier": "standard", "region": "eu"}

        self.start([(503, b""), (200, b"{}"), (200, b"{}")], fields=fields)
        device = self.device("d")
        device.say("REPORT 01")
        device.say("CHECKIN")
        bodies = [self.iof.next_request()["body"] for _ in range(3)]
        self.assertEqual(bodies, [
            {"report": "AQ==", "fields": {"tier": "standard", "region": "eu"}},
            {"report": "AQ==", "fields": {"tier": "standard", "region": "eu"}},
            {"fields": {"tier": "standard", "region": "eu"}},
        ])
        self.assertEqual(asked, ["d", "d", "d"])

    def test_no_fields_from_the_integrator_leaves_fields_out_and_empty_ones_clear_them(self):
        answers = iter([None, {}])
        self.start([(200, b"{}"), (200, b"{}")], fields=lambda device_id: next(answers))
        device = self.device("d")
        device.say("CHECKIN")
        self.assertEqual(self.iof.next_request()["body"], {})
        device.say("CHECKIN")
        self.assertEqual(self.iof.next_request()["body"], {"fields": {}})

    def test_fields_that_cannot_be_found_out_are_left_out(self):
        def fields(device_id):
            raise ConnectionError("the customer database is down")

        self.start([(200, b'{"flag_set": "AQ=="}')], fields=fields)
        device = self.device("d")
        device.say("REPORT 01")
        self.assertEqual(self.iof.next_request()["body"], {"report": "AQ=="})
        self.assertEqual(device.hear(), "SET 01")
        self.assertIn("device 'd': could not find out its fields, so they are left out "
                      "(ConnectionError('the customer database is down'))",
                      self.stderr.getvalue())

    def test_fields_that_are_not_text_are_left_out(self):
        import datetime
        answers = iter([{"installed": datetime.date(2026, 1, 1)}, {"tier", "standard"},
                        ["tier"], {1: "standard"}, {"tier": "standard"}])
        self.start([(200, b"{}")] * 4 + [(200, b'{"flag_set": "AQ=="}')],
                   fields=lambda device_id: next(answers))
        device = self.device("d")
        for _ in range(5):
            device.say("CHECKIN")
        self.assertEqual(device.hear(), "SET 01")
        bodies = [self.iof.next_request()["body"] for _ in range(5)]
        self.assertEqual(bodies, [{}] * 4 + [{"fields": {"tier": "standard"}}])
        self.assertEqual(self.stderr.getvalue().count("its fields are not a dict of text to text"), 4)

    def test_refusal_reaches_the_device_and_is_not_sent_again(self):
        self.start([(400, b'{"error": "malformed"}'), (200, b'{"flag_set": "Ag=="}')])
        device = self.device("d")
        device.say("REPORT 01")
        self.assertEqual(device.hear(), "REFUSED")
        device.say("REPORT 02")
        self.assertEqual(device.hear(), "SET 02")
        self.iof.next_request()
        self.assertEqual(self.iof.next_request()["body"], {"report": "Ag=="})
        self.assertIn("IoF refused the report: malformed", self.stderr.getvalue())

    def test_unavailable_or_no_answer_keeps_the_report_and_tries_again(self):
        # The first None ends the kept connection, whose call goes again at once on a new one.
        self.start([(503, b""), (429, b""), None, None, (500, b""), (200, b'{"flag_set": "Aw=="}')])
        device = self.device("d")
        device.say("REPORT 03")
        self.assertEqual(device.hear(), "SET 03")
        bodies = [self.iof.next_request()["body"] for _ in range(6)]
        self.assertEqual(bodies, [{"report": "Aw=="}] * 6)
        # Each wait doubles, up to the longest the operator set.
        waits = re.findall(r"will try again in (\d+) ms", self.stderr.getvalue())
        self.assertEqual(waits, ["1", "2", "4", "4"])

    def test_reports_go_in_order_one_at_a_time(self):
        self.start([(503, b""), (200, b"{}"), (200, b'{"flag_set": "BQ=="}')])
        device = self.device("d")
        device.say("REPORT 04")
        device.say("REPORT 05")
        self.assertEqual(device.hear(), "SET 05")
        bodies = [self.iof.next_request()["body"]["report"] for _ in range(3)]
        self.assertEqual(bodies, ["BA==", "BA==", "BQ=="])

    def test_rejected_key_or_unlisted_answer_stops_calls_and_keeps_the_report(self):
        for status, cause in [(401, "the connector key is wrong or revoked"),
                              (403, "the connector key is wrong or revoked"),
                              (404, "IoF's URL may be wrong")]:
            with self.subTest(status=status):
                # The answer is withheld until the second report is queued behind the first.
                self.start([])
                device = self.device("d")
                device.say("REPORT 01")
                device.say("REPORT 02")
                self.assertEqual(self.iof.next_request()["body"], {"report": "AQ=="})
                self.iof.answers.put((status, b'{"error": "unknown key"}'))
                self.iof.answers.put((200, b'{"flag_set": "Ag=="}'))
                with self.assertRaises(queue.Empty):
                    self.iof.requests.get(timeout=0.3)
                self.assertIn(f"IoF answered {status} (unknown key): {cause}", self.stderr.getvalue())
                self.assertIn("connector has stopped calling IoF", self.stderr.getvalue())

    def test_stop_applies_to_every_device(self):
        self.start([(401, b'{"error": "unknown key"}'), (200, b"{}")])
        first = self.device("a")
        first.say("REPORT 01")
        self.iof.next_request()
        self.stderr.wait_for("connector has stopped calling IoF")
        second = self.device("b")
        self.assertEqual(second.say("REPORT 02"), "OK")
        with self.assertRaises(queue.Empty):
            self.iof.requests.get(timeout=0.3)

    def test_devices_call_iof_independently(self):
        # The first device's answer is withheld while the second device's call is made.
        self.start([])
        first = self.device("a")
        second = self.device("b")
        first.say("REPORT 01")
        self.assertEqual(self.iof.next_request()["path"], "/connector/v1/devices/a/check-ins")
        second.say("REPORT 02")
        self.assertEqual(self.iof.next_request()["path"], "/connector/v1/devices/b/check-ins")
        self.iof.answers.put((200, b"{}"))
        self.iof.answers.put((200, b"{}"))

    def test_check_in_that_cannot_be_queued_is_not_acknowledged(self):
        self.start([(200, b'{"flag_set": "Cg=="}')])
        device = self.device("d")
        with mock.patch.object(threading.Thread, "start",
                               side_effect=RuntimeError("can't start new thread")):
            self.assertEqual(device.say("REPORT 01"),
                             "ERROR the device server cannot take the check-in now")
        self.assertIn("device 'd': cannot take the check-in now", self.stderr.getvalue())
        # Nothing was left queued for the device, so the next check-in is the one IoF sees.
        self.assertEqual(device.say("REPORT 02"), "OK")
        self.assertEqual(self.iof.next_request()["body"], {"report": "Ag=="})
        self.assertEqual(device.hear(), "SET 0a")

    def test_redirect_is_not_followed(self):
        self.start([(302, b"", {"Location": "/elsewhere"}), (200, b"{}")])
        device = self.device("d")
        device.say("REPORT 06")
        self.assertEqual(self.iof.next_request()["path"], "/connector/v1/devices/d/check-ins")
        with self.assertRaises(queue.Empty):
            self.iof.requests.get(timeout=0.3)
        self.assertIn("IoF answered 302", self.stderr.getvalue())

    def test_answer_that_is_not_a_check_in_answer_drops_the_report(self):
        self.start([(200, b"not json"), (200, b'{"flag_set": "!!"}'), (200, b'{"flag_set": "Bw=="}')])
        device = self.device("d")
        device.say("REPORT 01")
        device.say("REPORT 02")
        device.say("CHECKIN")
        self.assertEqual(device.hear(), "SET 07")
        self.assertEqual(self.stderr.getvalue().count("not a check-in answer"), 2)

    def test_set_for_a_device_not_connected_is_dropped(self):
        server = self.start([(200, b'{"flag_set": "CQ=="}')])
        server.send_to_device("gone", "set", b"\x08")
        device = self.device("gone")
        device.say("CHECKIN")
        self.assertEqual(device.hear(), "SET 09")

    def test_malformed_lines_are_answered_with_errors(self):
        self.start([])
        device = Device(self.address)
        self.addCleanup(device.socket.close)
        self.assertEqual(device.say("CHECKIN"), "ERROR say HELLO with the device ID first")
        self.assertEqual(device.say("HELLO"), "ERROR HELLO needs a device ID")
        self.assertEqual(device.say("HELLO d"), "OK")
        self.assertEqual(device.say("HELLO e"), "ERROR this connection already said HELLO")
        self.assertEqual(device.say("REPORT zz"), "ERROR REPORT needs the report as hex")
        self.assertEqual(device.say("REPORT"), "ERROR REPORT needs the report as hex")
        self.assertEqual(device.say("CHECKIN now"), "ERROR unknown line 'CHECKIN'")
        self.assertEqual(device.say("PING"), "ERROR unknown line 'PING'")
        device.socket.sendall(b"\xff\n")
        self.assertEqual(device.hear(), "ERROR the line is not UTF-8")
        self.assertTrue(self.iof.requests.empty())

    def test_line_too_long_closes_the_connection(self):
        self.start([], max_line_bytes=16)
        device = Device(self.address)
        self.addCleanup(device.socket.close)
        self.assertEqual(device.say("REPORT " + "00" * 8),
                         "ERROR the line is longer than this device server accepts")
        self.assertEqual(device.hear(), "")


class WorkerTest(unittest.TestCase):
    """The connector alone, with a fake IoF and the device server's part played by a
    `deliver` the test owns."""

    def start(self, answers, deliver):
        self.iof = FakeIoF(answers)
        self.addCleanup(self.iof.server_close)
        self.addCleanup(self.iof.shutdown)
        self.stderr = Stderr()
        stderr = redirect_stderr(self.stderr)
        stderr.__enter__()
        self.addCleanup(stderr.__exit__, None, None, None)
        connector = iof_connector.Connector(self.iof.url, KEY, 0.001, 0.004, WAIT_S, deliver)
        self.addCleanup(connector.stop)
        return connector

    def test_failed_delivery_does_not_stop_the_device_check_ins(self):
        delivered = queue.Queue()

        def deliver(device_id, kind, flag_set):
            delivered.put(flag_set)
            if flag_set == b"\x01":
                # What a write to a connection the device has just closed raises.
                raise ValueError("I/O operation on closed file")

        connector = self.start([(200, b'{"flag_set": "AQ=="}'), (200, b'{"flag_set": "Ag=="}')],
                               deliver)
        connector.check_in("d", None)
        self.assertEqual(delivered.get(timeout=WAIT_S), b"\x01")
        connector.check_in("d", None)
        self.assertEqual(delivered.get(timeout=WAIT_S), b"\x02")
        self.assertIn("device 'd': could not pass IoF's answer on", self.stderr.getvalue())

    def test_answer_that_drops_mid_body_does_not_stop_the_device_check_ins(self):
        delivered = queue.Queue()
        connector = self.start(
            [(503, b"short", {"Content-Length": "100"}), (200, b'{"flag_set": "AQ=="}'),
             (200, b'{"flag_set": "Ag=="}')],
            lambda device_id, kind, flag_set: delivered.put(flag_set))
        connector.check_in("d", None)
        self.assertEqual(delivered.get(timeout=WAIT_S), b"\x01")
        connector.check_in("d", None)
        self.assertEqual(delivered.get(timeout=WAIT_S), b"\x02")
        self.assertIn("device 'd': IoF did not answer", self.stderr.getvalue())

    def test_after_a_503_with_retry_after_the_call_waits_at_least_that_long(self):
        delivered = queue.Queue()
        connector = self.start(
            [(503, b"", {"Retry-After": "1", "Content-Length": "0"}),
             (200, b'{"flag_set": "AQ=="}')],
            lambda device_id, kind, flag_set: delivered.put(flag_set))
        started = time.monotonic()
        connector.check_in("d", None)
        self.assertEqual(delivered.get(timeout=WAIT_S), b"\x01")
        self.assertGreaterEqual(time.monotonic() - started, 1)
        self.assertIn("device 'd': will try again in 1000 ms", self.stderr.getvalue())

    def test_calls_one_after_another_use_one_connection(self):
        delivered = queue.Queue()
        connector = self.start(
            [(200, b'{"flag_set": "AQ=="}'), (503, b"{}"), (200, b'{"flag_set": "Ag=="}'),
             (200, b'{"flag_set": "Aw=="}')],
            lambda device_id, kind, flag_set: delivered.put(flag_set))
        for device, flag_set in (("a", b"\x01"), ("b", b"\x02"), ("c", b"\x03")):
            connector.check_in(device, None)
            self.assertEqual(delivered.get(timeout=WAIT_S), flag_set)
        self.assertEqual(len(self.iof.connections), 1)

    def test_a_connection_the_server_closed_while_idle_is_replaced(self):
        delivered = queue.Queue()
        connector = self.start(
            [(200, b'{"flag_set": "AQ=="}'), (200, b'{"flag_set": "Ag=="}')],
            lambda device_id, kind, flag_set: delivered.put(flag_set))
        connector.check_in("d", None)
        self.assertEqual(delivered.get(timeout=WAIT_S), b"\x01")
        self.iof.connections[0].shutdown(socket.SHUT_RDWR)
        connector.check_in("d", None)
        self.assertEqual(delivered.get(timeout=WAIT_S), b"\x02")
        self.assertEqual(len(self.iof.connections), 2)
        self.assertEqual(self.stderr.getvalue(), "")

    def test_a_kept_connection_that_ends_as_the_call_is_made_is_replaced_at_once(self):
        delivered = queue.Queue()
        connector = self.start(
            [(200, b'{"flag_set": "AQ=="}'), None, (200, b'{"flag_set": "Ag=="}')],
            lambda device_id, kind, flag_set: delivered.put(flag_set))
        connector.check_in("d", None)
        self.assertEqual(delivered.get(timeout=WAIT_S), b"\x01")
        connector.check_in("d", None)
        self.assertEqual(delivered.get(timeout=WAIT_S), b"\x02")
        self.assertEqual(len(self.iof.connections), 2)
        self.assertEqual(self.stderr.getvalue(), "")

    def test_calls_go_through_the_environments_proxy(self):
        delivered = queue.Queue()
        connector = self.start([(200, b'{"flag_set": "AQ=="}')],
                               lambda device_id, kind, flag_set: delivered.put(flag_set))
        host = self.iof.url.removeprefix("http://")
        connector._http = iof_connector._Http("http://iof.example/base", WAIT_S)
        with mock.patch.dict(os.environ, {"http_proxy": f"http://user:p%40ss@{host}", "no_proxy": ""}):
            connector.check_in("d", None)
            self.assertEqual(delivered.get(timeout=WAIT_S), b"\x01")
        self.assertEqual(self.iof.next_request()["path"],
                         "http://iof.example/base/connector/v1/devices/d/check-ins")

    def test_retry_after_is_read_only_as_whole_seconds(self):
        self.assertEqual(iof_connector.retry_after_s({"Retry-After": " 3 "}), 3)
        self.assertIsNone(iof_connector.retry_after_s({"Retry-After": "Wed, 21 Oct 2026 07:28:00 GMT"}))
        self.assertIsNone(iof_connector.retry_after_s({"Retry-After": "-1"}))
        self.assertIsNone(iof_connector.retry_after_s({}))

    def test_call_that_fails_unexpectedly_stops_calls_and_keeps_the_report(self):
        connector = self.start([(200, b"{}")], lambda device_id, kind, flag_set: None)
        # A report that is not bytes makes building the call raise.
        connector.check_in("d", "not bytes")
        self.stderr.wait_for("device 'd': the call to IoF failed (TypeError(")
        self.stderr.wait_for("connector has stopped calling IoF. Fix it and restart the connector.")
        connector.check_in("e", None)
        with self.assertRaises(queue.Empty):
            self.iof.requests.get(timeout=0.3)
        self.assertNotIn("will try again", self.stderr.getvalue())

    def test_devices_that_stop_checking_in_leave_no_thread_behind(self):
        delivered = queue.Queue()
        devices = 20
        connector = self.start([(200, b'{"flag_set": "AQ=="}')] * (devices + 1),
                               lambda device_id, kind, flag_set: delivered.put(device_id))
        for number in range(devices):
            connector.check_in(f"d{number}", None)
        self.assertEqual(sorted(delivered.get(timeout=WAIT_S) for _ in range(devices)),
                         sorted(f"d{number}" for number in range(devices)))
        deadline = time.monotonic() + WAIT_S
        # The fake IoF has a thread for each connection the connector keeps, which is not one.
        def workers():
            return [thread for thread in threading.enumerate() if "(_run)" in thread.name]

        for thread in workers():
            thread.join(timeout=max(0, deadline - time.monotonic()))
        self.assertEqual(workers(), [])
        # A device that checks in again gets a new worker.
        connector.check_in("d0", None)
        self.assertEqual(delivered.get(timeout=WAIT_S), "d0")


class CommandLineTest(unittest.TestCase):
    def test_missing_key_is_a_usage_error(self):
        stderr = io.StringIO()
        with redirect_stderr(stderr), self.assertRaises(SystemExit) as exit:
            iof_connector.main(["--listen", "127.0.0.1:0", "--iof-url", "http://x",
                                "--retry-ms", "1", "--retry-max-ms", "1", "--timeout-ms", "1",
                                "--max-line-bytes", "1"])
        self.assertEqual(exit.exception.code, 2)
        self.assertIn("IOF_CONNECTOR_KEY is not set", stderr.getvalue())

    def test_key_that_is_not_a_header_value_is_a_usage_error_that_hides_the_key(self):
        for key in ["secretkey\r", "secret key", "secret\u2019key"]:
            stderr = io.StringIO()
            with mock.patch.dict(os.environ, {"IOF_CONNECTOR_KEY": key}), \
                    redirect_stderr(stderr), self.assertRaises(SystemExit) as exit:
                iof_connector.main(["--listen", "127.0.0.1:0", "--iof-url", "http://x",
                                    "--retry-ms", "1", "--retry-max-ms", "1",
                                    "--timeout-ms", "1", "--max-line-bytes", "1"])
            self.assertEqual(exit.exception.code, 2)
            self.assertIn("IOF_CONNECTOR_KEY may hold only printable ASCII without spaces",
                          stderr.getvalue())
            self.assertNotIn("secret", stderr.getvalue())

    def test_bad_values_are_usage_errors(self):
        for arguments, message in [
            (["--listen", "7000"], "'7000' is not HOST:PORT"),
            (["--retry-ms", "0"], "'0' is not a whole number above 0"),
        ]:
            stderr = io.StringIO()
            base = {"--listen": "127.0.0.1:0", "--iof-url": "http://x", "--retry-ms": "1",
                    "--retry-max-ms": "1", "--timeout-ms": "1", "--max-line-bytes": "1"}
            base[arguments[0]] = arguments[1]
            argv = [part for pair in base.items() for part in pair]
            with redirect_stderr(stderr), self.assertRaises(SystemExit) as exit:
                iof_connector.main(argv)
            self.assertEqual(exit.exception.code, 2)
            self.assertIn(message, stderr.getvalue())


if __name__ == "__main__":
    unittest.main()
