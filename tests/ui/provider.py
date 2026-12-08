"""A test OIDC provider on a local port. It signs in whoever `person` names, with no page
of its own: its authorization endpoint sends the browser straight back to the server."""
import base64
import hashlib
import json
import secrets
import ssl
import threading
import time
import urllib.parse
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

from cryptography.hazmat.primitives import hashes
from cryptography.hazmat.primitives.asymmetric import ec, utils

CLIENT_ID = "iof-ui"
CLIENT_SECRET = "client-secret"
# What iof-server is told its callback is. The provider sends the browser to `callback`
# instead, which is set once the server has a port.
REDIRECT_URL = "https://127.0.0.1/ui/callback"


def _base64url(data):
    return base64.urlsafe_b64encode(data).rstrip(b"=").decode()


class Provider:
    def __init__(self, certificates):
        self.person = None
        self.callback = None
        self._key = ec.generate_private_key(ec.SECP256R1())
        self._codes = {}
        self._server = ThreadingHTTPServer(("127.0.0.1", 0), self._handler())
        tls = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
        tls.load_cert_chain(certificates / "tls.pem", certificates / "tls.key")
        self._server.socket = tls.wrap_socket(self._server.socket, server_side=True)
        self.issuer = f"https://127.0.0.1:{self._server.server_address[1]}"
        threading.Thread(target=self._server.serve_forever, daemon=True).start()

    def close(self):
        self._server.shutdown()
        self._server.server_close()

    def _token(self, nonce):
        now = int(time.time())
        claims = {
            "iss": self.issuer,
            "aud": CLIENT_ID,
            "sub": self.person["subject"],
            "name": self.person["name"],
            "groups": self.person["groups"],
            "nonce": nonce,
            "iat": now,
            "exp": now + 600,
        }
        header = {"alg": "ES256", "kid": "ec-1"}
        signed = ".".join(_base64url(json.dumps(part).encode()) for part in (header, claims))
        r, s = utils.decode_dss_signature(self._key.sign(signed.encode(), ec.ECDSA(hashes.SHA256())))
        return f"{signed}.{_base64url(r.to_bytes(32, 'big') + s.to_bytes(32, 'big'))}"

    def _jwks(self):
        point = self._key.public_key().public_numbers()
        key = {"kty": "EC", "crv": "P-256", "kid": "ec-1", "use": "sig", "alg": "ES256"}
        key["x"] = _base64url(point.x.to_bytes(32, "big"))
        key["y"] = _base64url(point.y.to_bytes(32, "big"))
        return {"keys": [key]}

    def _handler(self):
        provider = self

        class Handler(BaseHTTPRequestHandler):
            def log_message(self, *arguments):
                pass

            def answer(self, status, body=None, location=None):
                content = b"" if body is None else json.dumps(body).encode()
                self.send_response(status)
                if location:
                    self.send_header("Location", location)
                self.send_header("Content-Type", "application/json")
                self.send_header("Content-Length", str(len(content)))
                self.end_headers()
                self.wfile.write(content)

            def do_GET(self):
                url = urllib.parse.urlsplit(self.path)
                query = dict(urllib.parse.parse_qsl(url.query))
                if url.path == "/.well-known/openid-configuration":
                    self.answer(
                        200,
                        {
                            "issuer": provider.issuer,
                            "authorization_endpoint": f"{provider.issuer}/authorize",
                            "token_endpoint": f"{provider.issuer}/token",
                            "jwks_uri": f"{provider.issuer}/jwks",
                        },
                    )
                elif url.path == "/jwks":
                    self.answer(200, provider._jwks())
                elif url.path == "/authorize" and query.get("redirect_uri") == REDIRECT_URL:
                    code = secrets.token_urlsafe()
                    provider._codes[code] = (query["nonce"], query["code_challenge"])
                    back = urllib.parse.urlencode({"code": code, "state": query["state"]})
                    self.answer(302, location=f"{provider.callback}?{back}")
                else:
                    self.answer(404)

            def do_POST(self):
                length = int(self.headers["Content-Length"])
                form = dict(urllib.parse.parse_qsl(self.rfile.read(length).decode()))
                client = base64.b64encode(f"{CLIENT_ID}:{CLIENT_SECRET}".encode()).decode()
                nonce, challenge = provider._codes.pop(form.get("code"), (None, None))
                proof = _base64url(hashlib.sha256(form.get("code_verifier", "").encode()).digest())
                if self.headers["Authorization"] != f"Basic {client}" or proof != challenge:
                    self.answer(400, {"error": "invalid_grant"})
                else:
                    self.answer(200, {"id_token": provider._token(nonce), "token_type": "Bearer"})

        return Handler
