"""A local https server that publishes plugins, a publisher that signs them with a key made
for the test, in minisign's format, and a stand-in for GitHub that lists releases of them."""
import base64
import functools
import hashlib
import http.server
import json
import os
import ssl
import threading

from cryptography.hazmat.primitives.asymmetric import ed25519


def _line(content):
    return base64.b64encode(content).decode()


class Publisher:
    def __init__(self):
        self._pair = ed25519.Ed25519PrivateKey.generate()
        self._id = os.urandom(8)
        public = self._pair.public_key().public_bytes_raw()
        # The second line of its minisign.pub.
        self.key = _line(b"Ed" + self._id + public)
        self.fingerprint = hashlib.sha256(public).hexdigest()

    def sign(self, component, name, version):
        """A prehashed .minisig file over the component, naming the plugin and its version."""
        comment = f"iof-plugin name:{name} version:{version}"
        signature = self._pair.sign(hashlib.blake2b(component).digest())
        return (
            "untrusted comment: signature\n"
            f"{_line(b'ED' + self._id + signature)}\n"
            f"trusted comment: {comment}\n"
            f"{_line(self._pair.sign(signature + comment.encode()))}\n"
        )


class _Quiet(http.server.SimpleHTTPRequestHandler):
    def log_message(self, *_):
        pass


class Source:
    """Serves what is published, with the certificate certificates.make wrote to `directory`."""

    def __init__(self, directory):
        self._files = directory / "published"
        self._files.mkdir()
        handler = functools.partial(_Quiet, directory=self._files)
        self._server = http.server.ThreadingHTTPServer(("127.0.0.1", 0), handler)
        tls = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
        tls.load_cert_chain(directory / "tls.pem", directory / "tls.key")
        self._server.socket = tls.wrap_socket(self._server.socket, server_side=True)
        self.url = f"https://127.0.0.1:{self._server.server_port}"
        threading.Thread(target=self._server.serve_forever, daemon=True).start()

    def publish(self, path, component, signature):
        """Puts a component at `path` with its checksum and signature beside it, and returns
        its URL."""
        (self._files / path[1:]).write_bytes(component)
        (self._files / f"{path[1:]}.sha256").write_text(hashlib.sha256(component).hexdigest() + "\n")
        (self._files / f"{path[1:]}.minisig").write_text(signature)
        return self.url + path

    def close(self):
        self._server.shutdown()
        self._server.server_close()


class _Proxy(http.server.BaseHTTPRequestHandler):
    """An HTTPS proxy that answers as api.github.com itself, and connects to nothing."""

    def do_CONNECT(self):
        if self.path != "api.github.com:443":
            self.send_error(403)
            return
        self.send_response(200)
        self.end_headers()
        tls = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
        tls.load_cert_chain(self.server.directory / "tls.pem", self.server.directory / "tls.key")
        with tls.wrap_socket(self.connection, server_side=True) as connection:
            _GithubApi(connection, self.client_address, self.server)
        self.close_connection = True

    def log_message(self, *_):
        pass


class _GithubApi(http.server.BaseHTTPRequestHandler):
    def do_GET(self):
        # /repos/<owner>/<name>/releases?per_page=30&page=1
        repository = "/".join(self.path.split("/")[2:4])
        body = json.dumps(self.server.releases.get(repository, [])).encode()
        self.send_response(200)
        self.send_header("Content-Type", "application/json")
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)

    def log_message(self, *_):
        pass


class Forge:
    """GitHub's releases API, as a server reaches it through the proxy at `url`. It reads the
    certificate certificates.make wrote to `directory` at each call."""

    def __init__(self, directory):
        self._server = http.server.ThreadingHTTPServer(("127.0.0.1", 0), _Proxy)
        self._server.directory = directory
        self._server.releases = {}
        self.url = f"http://127.0.0.1:{self._server.server_port}"
        threading.Thread(target=self._server.serve_forever, daemon=True).start()

    def release(self, source, repository, version, plugin, component, signature):
        """Releases `plugin` as v`version` of `repository`, with its files on `source`."""
        name = f"iof-plugin-{plugin}-{version}.wasm"
        url = source.publish(f"/{name}", component, signature)
        assets = [
            {"name": name + ending, "browser_download_url": url + ending}
            for ending in ("", ".sha256", ".minisig")
        ]
        self._server.releases.setdefault(repository, []).append({"tag_name": f"v{version}", "assets": assets})

    def close(self):
        self._server.shutdown()
        self._server.server_close()
