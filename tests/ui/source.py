"""A local https server that publishes plugins, and a publisher that signs them with a key made
for the test, in minisign's format."""
import base64
import functools
import hashlib
import http.server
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
