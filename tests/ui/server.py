"""A real iof-server for one test, over HTTPS with its own database, certificates and test
signing key, and the calls that seed it: the operator API with an admin key, and the
check-in call as a connector makes it."""
import base64
import contextlib
import json
import os
import pathlib
import re
import sqlite3
import ssl
import subprocess
import threading
import urllib.parse
import urllib.request

import cbor2

import certificates
from provider import CLIENT_ID, CLIENT_SECRET, REDIRECT_URL, Provider

REPOSITORY = pathlib.Path(__file__).resolve().parents[2]
# The key pair the protocol's test vectors are signed with, never one a device trusts.
SIGNING_KEY = REPOSITORY / "protocol/vectors/keys/key-1-private.pem"
# The values a report gives for a flag's state and why it reverted (protocol/iof.cddl).
OFF, ON_TRIAL, CONFIRMED, REVERTED = 0, 1, 2, 3
RESET, FAILURE, LOST_CONTACT = 1, 2, 3
# A refusal's reason: the set's signature is by no key the device holds.
SIGNATURE = 1


def _secret(path, content):
    """A file only its owner can read, as the server requires of a secret."""
    path.touch(mode=0o600)
    path.write_bytes(content)


class Server:
    # The database and the admin key `iof-server init` made for this process's first server.
    _new_install = None

    def __init__(self, directory, environment=None, sign_in=True, refresh_seconds=None, tables=""):
        """`environment` adds variables to those the server runs with. With `sign_in` off
        the configuration has no `[oidc]` table. `refresh_seconds` is how often a page
        reads again, the server's default when left out. `tables` adds to the
        configuration."""
        program = os.environ.get("IOF_SERVER")
        if not program:
            raise RuntimeError("IOF_SERVER names no iof-server; run the tests with scripts/check.sh ui")
        certificates.make(directory)
        self.provider = Provider(directory)
        _secret(directory / "client-secret", CLIENT_SECRET.encode())
        _secret(directory / "signing-key.pem", SIGNING_KEY.read_bytes())
        config = directory / "iof.toml"
        # A JSON string is also a TOML string.
        quoted = json.dumps
        oidc = f"""
[oidc]
issuer = {quoted(self.provider.issuer)}
client_id = {quoted(CLIENT_ID)}
client_secret_file = {quoted(str(directory / "client-secret"))}
redirect_url = {quoted(REDIRECT_URL)}
session_seconds = 3600
groups_claim = "groups"

[[oidc.map]]
provider_group = "iof-admins"
role = "project_admin"

[[oidc.map]]
provider_group = "iof-viewers"
role = "viewer"

[[oidc.map]]
provider_group = "iof-editors"
role = "editor"
"""
        config.write_text(
            f"""
listen = "127.0.0.1:0"
database = {quoted(str(directory / "iof.db"))}
# Above the size of a plugin.
max_body_bytes = 1048576
request_timeout_seconds = 30
database_wait_ms = 10000
rate_limit_requests = 100000
rate_limit_window_seconds = 60
tls_cert = {quoted(str(directory / "tls.pem"))}
tls_key = {quoted(str(directory / "tls.key"))}

[signer]
kind = "file"
path = {quoted(str(directory / "signing-key.pem"))}
key_id = 1

# The most a plugin may be held to, so an install over it is refused.
[plugin_maximum]
memory_bytes = 134217728
call_timeout_ms = 10000

[webhooks]
timeout_seconds = 5
attempts = 1
first_retry_seconds = 1
keep_seconds = 3600

{f"[ui]{chr(10)}refresh_seconds = {refresh_seconds}" if refresh_seconds else ""}
{oidc if sign_in else ""}
{tables}
"""
        )
        self.admin_key = self._init(program, config, directory / "iof.db")
        self._tls = ssl.create_default_context(cafile=directory / "ca.pem")
        self._connector_key = None
        # The server trusts the test's authority for its calls to the provider.
        self._environment = {**os.environ, "SSL_CERT_FILE": str(directory / "ca.pem"), **(environment or {})}
        self._serve = [program, "serve", config]
        self._start()

    @classmethod
    def _init(cls, program, config, database):
        """Makes the `database` of a new install, and returns its admin key. Init waits for
        the disk at each migration, longer than all else a server takes to start, so it runs
        once and the servers after the first have a copy of what it made."""
        if cls._new_install is None:
            admin_key = subprocess.run(
                [program, "init", config, "seed"], check=True, capture_output=True, text=True
            ).stdout.strip()
            # Init leaves what it wrote in the write-ahead log beside the file.
            with contextlib.closing(sqlite3.connect(database)) as connection:
                busy, *_ = connection.execute("PRAGMA wal_checkpoint(TRUNCATE)").fetchone()
            assert not busy, "the write-ahead log is not all in the database"
            cls._new_install = database.read_bytes(), admin_key
        else:
            content, admin_key = cls._new_install
            _secret(database, content)
        return admin_key

    def _start(self):
        self._process = subprocess.Popen(
            self._serve, env=self._environment, stderr=subprocess.PIPE, text=True
        )
        self.log = []
        self.url = self._serving()
        self.provider.callback = f"{self.url}/callback"
        # The server logs each request, and stops if nothing reads the pipe.
        self._drain = threading.Thread(target=lambda: self.log.extend(self._process.stderr), daemon=True)
        self._drain.start()

    def _serving(self):
        for line in self._process.stderr:
            self.log.append(line)
            if line.startswith("iof-server: serving "):
                return line.split()[-1]
        raise RuntimeError("iof-server did not start:\n" + "".join(self.log))

    def _stop(self):
        self._process.terminate()
        self._process.wait()
        self._drain.join()

    def restart(self, without):
        """Serves the same database with the configuration's table `without` taken out. The
        server's URL is a new one."""
        self._stop()
        config = self._serve[-1]
        config.write_text(re.sub(rf"^\[{re.escape(without)}\]\n(?:.+\n)*", "", config.read_text(), flags=re.MULTILINE))
        self._start()

    def close(self):
        self._stop()
        self.provider.close()

    def api(self, method, path, body=None, key=None, project=None):
        """Calls the API, with the admin key when no other is given, in the key's own
        project when no other is named."""
        request = urllib.request.Request(
            self.url + path,
            method=method,
            data=None if body is None else json.dumps(body).encode(),
            headers={
                "Authorization": f"Bearer {key or self.admin_key}",
                "Content-Type": "application/json",
                **({"IoF-Project": project} if project else {}),
            },
        )
        with urllib.request.urlopen(request, context=self._tls, timeout=30) as response:
            content = response.read()
        return json.loads(content) if content else None

    def check_in(
        self,
        device,
        declared,
        states,
        fields=None,
        by_condition=(),
        firmware="1.4.0",
        hardware="rev-b",
        refuses=False,
        reason=RESET,
        connector_fields=None,
    ):
        """Checks `device` in with a full report: the flags it declares, the state of
        each flag in `states`, a name to a state value, and the `fields` it reports.
        The flags in `by_condition` are reported confirmed by their conditions. With
        `refuses` it refuses the set it was last sent, which no key it holds has signed. A
        flag it reverted, it reverted for `reason`. The connector gives `connector_fields`
        with the check-in."""
        if self._connector_key is None:
            made = self.api("POST", "/v1/keys", {"name": "gateway", "kind": "connector"})
            self._connector_key = made["key"]
        reported = []
        for name, state in states.items():
            entry = {0: name, 1: state}
            if state == REVERTED:
                entry |= {3: reason, 4: 1}
            if name in by_condition:
                entry[5] = True
            reported.append(entry)
        report = {
            0: [1, 0],
            1: device,
            2: 1,
            4: {0: firmware, 1: hardware, 2: [[name, False] for name in declared]},
            5: reported,
            7: [1],
        }
        if refuses:
            report |= {6: [0, SIGNATURE], 7: [9]}
        if fields is not None:
            report[8] = fields
        body = {"report": base64.b64encode(cbor2.dumps(report)).decode()}
        if connector_fields is not None:
            body["fields"] = connector_fields
        self.api(
            "POST",
            f"/connector/v1/devices/{urllib.parse.quote(device, safe='')}/check-ins",
            body,
            key=self._connector_key,
        )
