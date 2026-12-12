"""The certificates the other tests serve with pass strict X.509 checking."""
import ssl

import pytest

import certificates


@pytest.mark.parametrize("name", ["127.0.0.1", "api.github.com"])
def test_a_strict_client_accepts_the_certificate(tmp_path, name):
    certificates.make(tmp_path)
    server = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
    server.load_cert_chain(tmp_path / "tls.pem", tmp_path / "tls.key")
    client = ssl.create_default_context(cafile=tmp_path / "ca.pem")
    # The default from Python 3.13, set here so that an older Python checks it too.
    client.verify_flags |= ssl.VERIFY_X509_STRICT
    to_server, to_client = ssl.MemoryBIO(), ssl.MemoryBIO()
    sides = [
        client.wrap_bio(to_client, to_server, server_hostname=name),
        server.wrap_bio(to_server, to_client, server_side=True),
    ]
    # Each side goes as far as the other's last message lets it.
    for _ in range(3):
        for side in sides:
            try:
                side.do_handshake()
            except ssl.SSLWantReadError:
                pass
    assert sides[0].version() is not None
