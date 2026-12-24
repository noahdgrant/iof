#!/usr/bin/env python3
"""A device server for a plain TCP line protocol, with an IoF connector in it.

Devices connect over TCP and speak the line protocol README.md defines. For each check-in
and each report, the connector calls IoF's check-in call and passes back to the device
the flag set IoF answers, as "Connector interface" in design/protocol.md says.
It uses only the Python standard library.
"""

import argparse
import base64
import binascii
import collections
import http.client
import json
import os
import selectors
import socketserver
import sys
import threading
import urllib.parse
import urllib.request


def log(message):
    print(f"iof-connector: {message}", file=sys.stderr, flush=True)


def device_fields(device_id):
    """Returns what your systems know about the device and the device does not, such as a
    customer's tier, as a dict of field name to text: the values of the project's device
    fields defined as set by the connector. Write it here, or pass your own to serve().

    The connector calls it before each call to IoF for the device, so the values must be
    all you know each time: IoF replaces what it had with them, and {} clears them. Return
    None, or raise, when you can't find them out, such as when your database is down: the
    call then leaves `fields` out and the device keeps the values it has. Until you write
    it, it returns None, and the connector sends no fields. It runs on the device's own
    thread, so a slow lookup holds up only that device's calls.
    """
    return None


class _Http:
    """Calls IoF over connections it keeps open and uses again, one for each call under way
    at once. It follows no redirect, so the connector key goes to IoF's URL and nowhere else.
    It goes through the proxy the environment names, such as in HTTPS_PROXY."""

    def __init__(self, url, timeout_s):
        self._url = urllib.parse.urlsplit(url)
        self._timeout_s = timeout_s
        self._lock = threading.Lock()
        # The connections no call is using, the one used last at the end.
        self._idle = []
        self._closed = False

    def post(self, path, body, headers):
        """Returns the answer's status, headers and body."""
        kept = self._take()
        if kept is not None:
            try:
                return self._post_on(kept, path, body, headers)
            except ConnectionError:
                # The server closed it as the call was made. Sending again is safe: IoF
                # knows a report it has seen.
                pass
        return self._post_on(self._new(), path, body, headers)

    def _post_on(self, connection, path, body, headers):
        try:
            connection.request("POST", self._target(path), body,
                               {**headers, **self._proxy_headers()})
            with connection.getresponse() as response:
                answer = response.status, response.headers, response.read()
        except BaseException:
            connection.close()
            raise
        self._keep(connection)
        return answer

    def close(self):
        with self._lock:
            self._closed = True
            idle, self._idle = self._idle, []
        for connection in idle:
            connection.close()

    def _take(self):
        """An idle connection the server has not closed, or None."""
        with self._lock:
            self._drop_closed()
            return self._idle.pop() if self._idle else None

    def _keep(self, connection):
        with self._lock:
            # http.client has closed it when the server said it would.
            if connection.sock is not None and not self._closed:
                self._drop_closed()
                self._idle.append(connection)
                return
        connection.close()

    def _drop_closed(self):
        """Closes the idle connections the server has closed, so they do not add up. Nothing
        is due on an idle connection, so one with something to read has ended."""
        if not self._idle:
            return
        with selectors.DefaultSelector() as selector:
            for connection in self._idle:
                selector.register(connection.sock, selectors.EVENT_READ, connection)
            ended = [key.data for key, _ in selector.select(0)]
        for connection in ended:
            self._idle.remove(connection)
            connection.close()

    def _proxy(self):
        """The proxy for IoF's URL, or None."""
        if urllib.request.proxy_bypass(self._url.netloc.rpartition("@")[2]):
            return None
        proxy = urllib.request.getproxies().get(self._url.scheme)
        if not proxy:
            return None
        return urllib.parse.urlsplit(proxy if "://" in proxy else f"http://{proxy}")

    def _new(self):
        kinds = {"http": http.client.HTTPConnection, "https": http.client.HTTPSConnection}
        if self._url.scheme not in kinds or not self._url.hostname:
            raise ValueError("IoF's URL is not an http:// or https:// URL")
        proxy = self._proxy()
        to = proxy or self._url
        connection = kinds[self._url.scheme](to.hostname, to.port, timeout=self._timeout_s)
        if proxy and self._url.scheme == "https":
            connection.set_tunnel(self._url.hostname, self._url.port, _proxy_authorization(proxy))
        return connection

    def _target(self, path):
        """What the request line names: a proxy of plain HTTP is given the whole URL."""
        path = self._url.path + path
        if self._url.scheme == "http" and self._proxy():
            return f"http://{self._url.netloc.rpartition('@')[2]}{path}"
        return path

    def _proxy_headers(self):
        proxy = self._proxy() if self._url.scheme == "http" else None
        return _proxy_authorization(proxy) if proxy else {}


def _proxy_authorization(proxy):
    if proxy.username is None:
        return {}
    user = f"{urllib.parse.unquote(proxy.username)}:{urllib.parse.unquote(proxy.password or '')}"
    return {"Proxy-Authorization": f"Basic {base64.b64encode(user.encode()).decode()}"}


class Connector:
    """Calls IoF for each check-in, one device's calls in order and one at a time.

    `deliver(device_id, kind, flag_set)` passes IoF's answer to the device: kind "set"
    with the flag set's bytes, or "refusal" with None when IoF answered 400.
    `fields(device_id)` returns the device's fields, as device_fields() says.
    """

    def __init__(self, iof_url, connector_key, retry_s, retry_max_s, timeout_s, deliver,
                 fields=device_fields):
        self._key = connector_key
        self._retry_s = retry_s
        self._retry_max_s = retry_max_s
        self._deliver = deliver
        self._fields = fields
        self._http = _Http(iof_url.rstrip("/"), timeout_s)
        self._lock = threading.Lock()
        self._queues = {}
        self._stopped = threading.Event()
        self._halted = False

    def check_in(self, device_id, report):
        """Queues a check-in for `device_id`, with `report` bytes or None. Returns False
        when it cannot be queued, so the device keeps the report."""
        with self._lock:
            items = self._queues.get(device_id)
            if items is not None:
                items.append(report)
                return True
            items = collections.deque([report])
            try:
                # The worker's first step takes the lock, so it starts once the queue is in.
                threading.Thread(
                    target=self._run, args=(device_id, items), daemon=True
                ).start()
            except RuntimeError as error:
                log(f"device {device_id!r}: cannot take the check-in now ({error})")
                return False
            self._queues[device_id] = items
            return True

    def stop(self):
        self._stopped.set()
        self._http.close()

    def _run(self, device_id, items):
        """Makes one device's calls in order, and ends when its queue is empty so that a
        device that stops checking in leaves no thread behind."""
        while True:
            with self._lock:
                report = items[0]
            wait_s = self._retry_s
            while True:
                if self._halted or self._stopped.is_set():
                    # Keeps the report: a connector that stops keeps what IoF has not taken.
                    return
                try:
                    outcome, flag_set = self._call(device_id, report)
                except Exception as error:  # Only a return may end the worker that owns the queue.
                    # Nobody classified this failure, so repeating it would hide it.
                    self._halted = True
                    log(
                        f"device {device_id!r}: the call to IoF failed ({error!r}), so the "
                        "connector has stopped calling IoF. Fix it and restart the connector."
                    )
                    return
                if outcome == "halt":
                    return
                if outcome != "retry":
                    break
                # A server that turns a fleet away answers 503 with Retry-After, so calling
                # sooner would only add to what it can't serve.
                this_wait_s = max(wait_s, flag_set or 0)
                log(f"device {device_id!r}: will try again in {round(this_wait_s * 1000)} ms")
                self._stopped.wait(this_wait_s)
                wait_s = min(wait_s * 2, self._retry_max_s)
            if outcome in ("set", "refusal"):
                try:
                    self._deliver(device_id, outcome, flag_set)
                except Exception as error:  # One failed delivery must not end the worker.
                    log(f"device {device_id!r}: could not pass IoF's answer on ({error!r})")
            with self._lock:
                items.popleft()
                if not items:
                    del self._queues[device_id]
                    return

    def _call(self, device_id, report):
        """Makes one check-in call. Returns ("set", bytes), ("nothing", None),
        ("refusal", None), ("halt", None) or ("retry", the seconds the answer's
        Retry-After gives, or None)."""
        path = f"/connector/v1/devices/{urllib.parse.quote(device_id, safe='')}/check-ins"
        body = {} if report is None else {"report": base64.b64encode(report).decode()}
        fields = self._fields_of(device_id)
        if fields is not None:
            body["fields"] = fields
        headers = {
            "Authorization": f"Bearer {self._key}",
            "Content-Type": "application/json",
        }
        try:
            status, answered, answer = self._http.post(path, json.dumps(body).encode(), headers)
            after_s = retry_after_s(answered)
        except (OSError, http.client.HTTPException) as error:
            log(f"device {device_id!r}: IoF did not answer ({error})")
            return "retry", None
        if status == 200:
            try:
                encoded = json.loads(answer).get("flag_set")
                if encoded is None:
                    return "nothing", None
                return "set", base64.b64decode(encoded, validate=True)
            except (ValueError, AttributeError, TypeError, binascii.Error):
                # IoF took the report, so it is not sent again; the next check-in
                # fetches the set.
                log(f"device {device_id!r}: IoF answered 200 with a body that is not a check-in answer")
                return "nothing", None
        if status == 400:
            log(f"device {device_id!r}: IoF refused the report: {_reason(answer)}")
            return "refusal", None
        if status == 429 or 500 <= status <= 599:
            log(f"device {device_id!r}: IoF answered {status}")
            return "retry", after_s
        # 401 and 403 mean the key is wrong or revoked. Any other answer is one the
        # protocol does not list, and repeating it would hide it. Either way the operator
        # has to act, and the reports wait for them.
        self._halted = True
        cause = "the connector key is wrong or revoked" if status in (401, 403) else "IoF's URL may be wrong"
        log(
            f"IoF answered {status} ({_reason(answer)}): {cause}, so the connector has "
            "stopped calling IoF. Fix it and restart the connector."
        )
        return "halt", None


    def _fields_of(self, device_id):
        try:
            fields = self._fields(device_id)
        except Exception as error:  # Whatever the integrator's lookup raises, it did not find them.
            log(f"device {device_id!r}: could not find out its fields, so they are left out ({error!r})")
            return None
        if fields is None:
            return None
        if not isinstance(fields, dict) or not all(
            isinstance(name, str) and isinstance(value, str) for name, value in fields.items()
        ):
            # Anything else may not be JSON, and building the call would fail for good.
            log(f"device {device_id!r}: its fields are not a dict of text to text, so they are "
                f"left out ({fields!r})")
            return None
        return dict(fields)


def retry_after_s(headers):
    """The seconds an answer's Retry-After says to wait, when it gives a whole number of
    them, as IoF does, or None. An HTTP date, which IoF never sends, is ignored."""
    value = headers.get("Retry-After") if headers is not None else None
    if value is None or not value.strip().isdigit():
        return None
    return int(value.strip())


def _reason(answer):
    try:
        return json.loads(answer)["error"]
    except (ValueError, KeyError, TypeError):
        return "no reason given"


class DeviceServer(socketserver.ThreadingTCPServer):
    """Accepts device connections and speaks the line protocol in README.md."""

    daemon_threads = True
    allow_reuse_address = True

    def __init__(self, address, max_line_bytes, connector_factory):
        self.max_line_bytes = max_line_bytes
        self._connections = {}
        self._connections_lock = threading.Lock()
        self.connector = connector_factory(self.send_to_device)
        super().__init__(address, _DeviceHandler)

    def send_to_device(self, device_id, kind, flag_set):
        with self._connections_lock:
            handler = self._connections.get(device_id)
        if handler is None:
            # The device is not reachable; its next check-in fetches the set again.
            return
        handler.send("SET " + flag_set.hex() if kind == "set" else "REFUSED")

    def attach(self, device_id, handler):
        with self._connections_lock:
            self._connections[device_id] = handler

    def detach(self, device_id, handler):
        with self._connections_lock:
            if self._connections.get(device_id) is handler:
                del self._connections[device_id]

    def server_close(self):
        self.connector.stop()
        super().server_close()


class _DeviceHandler(socketserver.StreamRequestHandler):
    def setup(self):
        super().setup()
        self._write_lock = threading.Lock()

    def send(self, line):
        with self._write_lock:
            self._write(line)

    def _write(self, line):
        try:
            self.wfile.write(line.encode() + b"\n")
            self.wfile.flush()
        except (OSError, ValueError):
            # The device has gone; ValueError is a write after the handler closed wfile.
            pass

    def _check_in(self, device_id, report):
        # Holding the write lock keeps a SET for this check-in from reaching the device
        # before the OK that acknowledges it.
        with self._write_lock:
            if self.server.connector.check_in(device_id, report):
                self._write("OK")
            else:
                self._write("ERROR the device server cannot take the check-in now")

    def handle(self):
        server = self.server
        device_id = None
        try:
            while True:
                line = self.rfile.readline(server.max_line_bytes + 1)
                if not line:
                    return
                if len(line) > server.max_line_bytes or not line.endswith(b"\n"):
                    self.send("ERROR the line is longer than this device server accepts")
                    return
                try:
                    text = line.rstrip(b"\r\n").decode("utf-8")
                except UnicodeDecodeError:
                    self.send("ERROR the line is not UTF-8")
                    continue
                command, _, argument = text.partition(" ")
                if command == "HELLO":
                    if device_id is not None:
                        self.send("ERROR this connection already said HELLO")
                    elif not argument:
                        self.send("ERROR HELLO needs a device ID")
                    else:
                        device_id = argument
                        server.attach(device_id, self)
                        self.send("OK")
                elif device_id is None:
                    self.send("ERROR say HELLO with the device ID first")
                elif command == "CHECKIN" and not argument:
                    self._check_in(device_id, None)
                elif command == "REPORT":
                    try:
                        report = bytes.fromhex(argument)
                    except ValueError:
                        report = b""
                    if not report:
                        self.send("ERROR REPORT needs the report as hex")
                        continue
                    self._check_in(device_id, report)
                else:
                    self.send(f"ERROR unknown line {command!r}")
        finally:
            if device_id is not None:
                server.detach(device_id, self)


def serve(listen, iof_url, connector_key, retry_ms, retry_max_ms, timeout_ms, max_line_bytes,
          fields=device_fields):
    """Returns a DeviceServer bound to `listen`, (host, port), not yet serving. `fields`
    returns a device's fields, as device_fields() says."""
    return DeviceServer(
        listen,
        max_line_bytes,
        lambda deliver: Connector(
            iof_url, connector_key, retry_ms / 1000, retry_max_ms / 1000,
            timeout_ms / 1000, deliver, fields
        ),
    )


def _address(text):
    host, _, port = text.rpartition(":")
    if not host or not port.isdigit():
        raise argparse.ArgumentTypeError(f"{text!r} is not HOST:PORT")
    return host, int(port)


def _positive(text):
    if not text.isdigit() or int(text) == 0:
        raise argparse.ArgumentTypeError(f"{text!r} is not a whole number above 0")
    return int(text)


def main(argv=None):
    parser = argparse.ArgumentParser(
        description="A device server for the IoF line protocol, with an IoF connector. "
        "The connector key comes from the IOF_CONNECTOR_KEY environment variable."
    )
    parser.add_argument("--listen", type=_address, required=True, metavar="HOST:PORT",
                        help="where devices connect")
    parser.add_argument("--iof-url", required=True, help="IoF's base URL, such as https://iof.example")
    parser.add_argument("--retry-ms", type=_positive, required=True,
                        help="how long to wait before calling IoF again after 429, 5xx or no "
                        "answer; each wait doubles, up to --retry-max-ms")
    parser.add_argument("--retry-max-ms", type=_positive, required=True,
                        help="the longest wait between calls for one report")
    parser.add_argument("--timeout-ms", type=_positive, required=True,
                        help="how long to wait for IoF to answer one call")
    parser.add_argument("--max-line-bytes", type=_positive, required=True,
                        help="the longest line a device may send, newline included")
    arguments = parser.parse_args(argv)
    key = os.environ.get("IOF_CONNECTOR_KEY")
    if not key:
        parser.error("IOF_CONNECTOR_KEY is not set")
    # http.client puts an illegal header value, key and all, in its error message,
    # which the connector would log. Refuse such a key here without echoing it.
    if not all("!" <= character <= "~" for character in key):
        parser.error("IOF_CONNECTOR_KEY may hold only printable ASCII without spaces")
    server = serve(arguments.listen, arguments.iof_url, key, arguments.retry_ms,
                   arguments.retry_max_ms, arguments.timeout_ms, arguments.max_line_bytes)
    host, port = server.server_address[:2]
    log(f"devices connect to {host}:{port}")
    try:
        server.serve_forever()
    except KeyboardInterrupt:
        pass
    finally:
        server.server_close()
    return 0


if __name__ == "__main__":
    sys.exit(main())
