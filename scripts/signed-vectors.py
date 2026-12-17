#!/usr/bin/env python3
"""Makes and checks the signed flag set vectors in protocol/vectors/signed-flag-set.

A vector is a COSE_Sign1 flag set in hex (design/protocol.md), signed with
a test key from protocol/vectors/keys (published, so never for a real
device). Its `#` header gives the device it is delivered to and the outcome
the agent core must reach:

    # device: <device ID>
    # keys: <key IDs the firmware holds, space-separated>
    # held: <set number the device holds>
    # storage: <bytes the firmware allotted to the flag set>
    # expect: accept | refuse <reason>

Reasons are the reason-* rules in protocol/iof.cddl. Each vector has exactly
the defect its expected outcome names and no other, so the order in which an
implementation makes its checks does not change the outcome.

`make` rewrites every vector from CASES; ECDSA signatures are random, so the
bytes change on each run. `check` reads only the files: it verifies each
vector's envelope, signature, payload schema and expected outcome, and that
each public key matches its private key.
"""
import io
import pathlib
import re
import subprocess
import sys
import tempfile

try:
    import cbor2
except ImportError:
    sys.exit("python3 cbor2 not found: python3 -m pip install -r scripts/requirements.txt")
try:
    from cryptography.exceptions import InvalidSignature
    from cryptography.hazmat.primitives import hashes, serialization
    from cryptography.hazmat.primitives.asymmetric import ec, utils
except ImportError:
    sys.exit("python3 cryptography not found: python3 -m pip install -r scripts/requirements.txt")

VECTORS = pathlib.Path("protocol/vectors/signed-flag-set")
KEYS = pathlib.Path("protocol/vectors/keys")
EXTERNAL_AAD = b"iof-flag-set"
ESP256 = -9
SUPPORTED_MAJORS = (1, 2)


def reasons():
    """The refusal reasons, read from the reason-* rules in protocol/iof.cddl."""
    text = pathlib.Path("protocol/iof.cddl").read_text()
    return {int(n): name for name, n in re.findall(r"^reason-(\S+) = (\d+)", text, re.M)}


def key_id_bytes(key_id):
    return key_id.to_bytes(max(1, (key_id.bit_length() + 7) // 8), "big")


def sig_structure(protected, payload):
    return cbor2.dumps(["Signature1", protected, EXTERNAL_AAD, payload])


def private_key(key_id):
    return serialization.load_pem_private_key((KEYS / f"key-{key_id}-private.pem").read_bytes(), None)


def sign(protected, payload, key_id):
    """The 64-byte ESP256 signature of a COSE_Sign1 with this protected header and payload."""
    der = private_key(key_id).sign(sig_structure(protected, payload), ec.ECDSA(hashes.SHA256()))
    r, s = utils.decode_dss_signature(der)
    return r.to_bytes(32, "big") + s.to_bytes(32, "big")


def envelope(protected, payload, signature):
    return cbor2.dumps(cbor2.CBORTag(18, [protected, {}, payload, signature]))


def public_point(key):
    return key.public_bytes(serialization.Encoding.X962, serialization.PublicFormat.UncompressedPoint)


def read_hex(path):
    header, body = {}, []
    for line in path.read_text().splitlines():
        if line.startswith("#"):
            key, sep, value = line[1:].strip().partition(": ")
            if sep and key in ("device", "keys", "held", "storage", "expect"):
                header[key] = value
        else:
            body.append(line)
    return header, bytes.fromhex(" ".join(body))


def write_hex(path, comments, data):
    lines = [f"# {c}" for c in comments]
    lines += [data[i:i + 16].hex(" ") for i in range(0, len(data), 16)]
    path.write_text("\n".join(lines) + "\n")


# The device every vector is delivered to, unless a case changes it.
DEVICE = {"device": "dev-1", "keys": [1], "held": 1764547100000, "storage": 512}
NUMBER = 1764547200000


def payload(changes):
    p = {0: [1, 0], 1: "dev-1", 2: NUMBER, 3: [], 4: []}
    p.update(changes)
    return p


CASES = [
    ("ok-new-device", "an empty set that asks for a full report, as a new device gets",
     payload({5: True}), 1, {}, "accept"),
    ("ok-flags", "flags with an exact limit, a range limit and a retry; one disabled flag",
     payload({3: [{0: "fast-boot"},
                    {0: "new-radio", 1: ["2.1.0-rc1", [[2, 0, 0], None]]},
                    {0: "low-power", 1: [[None, [3, 4, 5]]], 2: 7}],
                4: ["old-sensor"]}),
     1, {}, "accept"),
    ("ok-unknown-fields", "version 1.1 adds key 6 to the set and key 3 to a flag; an agent at 1.0 applies it",
     payload({0: [1, 1], 3: [{0: "fast-boot", 3: "added in 1.1"}], 6: [1, 2, 3]}),
     1, {}, "accept"),
    ("ok-second-key", "signed with key 2, held by a device that holds keys 1 and 2",
     payload({3: [{0: "fast-boot"}]}), 2, {"keys": [1, 2]}, "accept"),
    ("ok-identifiers", "version 2.0: each flag as the identifier of its name; fast-boot, new-radio with a "
     "range, low-power retried, old-sensor disabled",
     payload({0: [2, 0], 3: [{0: 0x397e43c2}, {0: 0xcc31f44f, 1: [[[2, 0, 0], None]]},
                            {0: 0x2abe3bcd, 2: 7}], 4: [0x4cf4ccdf]}),
     1, {}, "accept"),
    ("ok-dotted", "version 2.1: new-radio with ranges whose ends have two, three and four numbers",
     payload({0: [2, 1], 3: [{0: 0xcc31f44f, 1: [[[38, 30], [38, 40]], [[1, 2, 3], None],
                                                 [[1, 2, 3, 4], [1, 2, 3, 9]]]}]}),
     1, {}, "accept"),
    ("ok-large", "thirty flags, so the payload's length takes two bytes in the signed bytes",
     payload({3: [{0: f"flag-{i:02}"} for i in range(30)]}), 1, {"storage": 1024}, "accept"),
    ("refuse-signature-key", "signed with key 2, which the device does not hold",
     payload({3: [{0: "fast-boot"}]}), 2, {}, "refuse 1"),
    ("refuse-signature-altered", "signed with key 1, then one payload byte changed",
     payload({3: [{0: "fast-boot"}]}), 1, {"alter": True}, "refuse 1"),
    ("refuse-device", "names another device",
     payload({1: "dev-2"}), 1, {}, "refuse 2"),
    ("refuse-older", "a lower number than the set the device holds",
     payload({2: 1764547000000}), 1, {}, "refuse 3"),
    ("refuse-too-large", "larger than the storage the firmware allotted, even without its envelope",
     payload({3: [{0: "fast-boot"}]}), 1, {"storage": 16}, "refuse 4"),
    ("refuse-version", "protocol version 3.0, a major version the agent does not read",
     payload({0: [3, 0]}), 1, {}, "refuse 5"),
    ("refuse-malformed", "validly signed, but key 3 holds text where the schema wants a list of flags",
     payload({3: "fast-boot"}), 1, {}, "refuse 6"),
]


def make():
    VECTORS.mkdir(exist_ok=True)
    for old in VECTORS.glob("*.hex"):
        old.unlink()
    for name, description, body, key_id, changes, expect in CASES:
        device = {**DEVICE, **{k: v for k, v in changes.items() if k in DEVICE}}
        protected = cbor2.dumps({1: ESP256, 4: key_id_bytes(key_id)})
        signed = cbor2.dumps(body)
        signature = sign(protected, signed, key_id)
        if changes.get("alter"):
            signed = signed.replace(b"fast-boot", b"fast-boob")
        message = envelope(protected, signed, signature)
        write_hex(VECTORS / f"{name}.hex", [
            description,
            f"device: {device['device']}",
            f"keys: {' '.join(str(k) for k in device['keys'])}",
            f"held: {device['held']}",
            f"storage: {device['storage']}",
            f"expect: {expect}",
        ], message)
    for key_id in (1, 2):
        write_hex(KEYS / f"key-{key_id}-public.hex", ["P-256 public key, uncompressed point"],
                  public_point(private_key(key_id).public_key()))


def strict_loads(data):
    """Decode one CBOR item. Raises ValueError if any byte follows it."""
    stream = io.BytesIO(data)
    item = cbor2.CBORDecoder(stream).decode()
    if stream.tell() != len(data):
        raise ValueError(f"{len(data) - stream.tell()} bytes after the CBOR item")
    return item


def matches_schema(cbor, cddl):
    with tempfile.TemporaryDirectory() as work:
        schema, message = pathlib.Path(work, "schema.cddl"), pathlib.Path(work, "message.cbor")
        schema.write_text("root = flag-set\n" + pathlib.Path("protocol/iof.cddl").read_text())
        message.write_bytes(cbor)
        # `cddl validate` exits 0 either way, so read its output.
        result = subprocess.run([cddl, "validate", "--cddl", str(schema), "--cbor", str(message)],
                                capture_output=True, text=True)
        return "is successful" in result.stdout + result.stderr


def failed_checks(path, cddl):
    """The refusal reasons the vector at path earns. Raises ValueError if it is not a vector."""
    header, message = read_hex(path)
    missing = {"device", "keys", "held", "storage", "expect"} - header.keys()
    if missing:
        raise ValueError(f"header lacks {', '.join(sorted(missing))}")
    keys = {int(k) for k in header["keys"].split()}
    envelope = strict_loads(message)
    if not (isinstance(envelope, cbor2.CBORTag) and envelope.tag == 18
            and isinstance(envelope.value, (list, tuple)) and len(envelope.value) == 4):
        raise ValueError("not a tagged COSE_Sign1 message")
    protected, unprotected, signed, signature = envelope.value
    if not all(isinstance(b, bytes) for b in (protected, signed, signature)):
        raise ValueError("protected header, payload and signature must be byte strings")
    headers = strict_loads(protected)
    if not isinstance(headers, dict) or unprotected != {} or set(headers) != {1, 4} or headers[1] != ESP256:
        raise ValueError("protected header must be exactly alg ESP256 and kid; unprotected empty")
    if len(signature) != 64:
        raise ValueError("signature is not 64 bytes")

    failed = set()
    held_key = next((k for k in keys if key_id_bytes(k) == headers[4]), None)
    try:
        if held_key is None:
            raise InvalidSignature
        point = read_hex(KEYS / f"key-{held_key}-public.hex")[1]
        public = ec.EllipticCurvePublicKey.from_encoded_point(ec.SECP256R1(), point)
        der = utils.encode_dss_signature(int.from_bytes(signature[:32], "big"), int.from_bytes(signature[32:], "big"))
        public.verify(der, sig_structure(protected, signed), ec.ECDSA(hashes.SHA256()))
    except InvalidSignature:
        failed.add(1)
    body = strict_loads(signed)
    if not isinstance(body, dict):
        raise ValueError("payload is not a CBOR map")
    version, device, number = body.get(0), body.get(1), body.get(2)
    supported = isinstance(version, list) and version[:1] in [[m] for m in SUPPORTED_MAJORS]
    if not supported:
        failed.add(5)
    # The schema describes only the supported versions, so it judges no other.
    if (supported or not isinstance(version, list)) and not matches_schema(signed, cddl):
        failed.add(6)
    if device != header["device"]:
        failed.add(2)
    if not isinstance(number, int) or number < int(header["held"]):
        failed.add(3)
    elif number == int(header["held"]):
        raise ValueError("set number equals the held one, which is neither applied nor refused")
    if len(message) > int(header["storage"]):
        failed.add(4)
    if 4 in failed and len(signed) <= int(header["storage"]):
        raise ValueError("too large only with its envelope; make the payload alone too large")
    return failed, header["expect"]


def check(cddl):
    problems = []
    for key_id in (1, 2):
        if read_hex(KEYS / f"key-{key_id}-public.hex")[1] != public_point(private_key(key_id).public_key()):
            problems.append(f"{KEYS}/key-{key_id}-public.hex: does not match key-{key_id}-private.pem")
    vectors = sorted(VECTORS.glob("*.hex"))
    reasons_seen = set()
    for path in vectors:
        try:
            failed, expect = failed_checks(path, cddl)
        except (ValueError, KeyError, cbor2.CBORDecodeError) as error:
            problems.append(f"{path}: {error}")
            continue
        got = "accept" if not failed else " ".join(f"refuse {r}" for r in sorted(failed))
        if got != expect:
            problems.append(f"{path}: expected {expect}, got {got}")
        reasons_seen |= failed
    known = reasons()
    if not known:
        problems.append("protocol/iof.cddl: no reason-* rules")
    for reason in sorted(set(known) - reasons_seen):
        problems.append(f"{VECTORS}: no vector is refused for {known[reason]} (reason {reason})")
    if problems:
        print("\n".join(problems))
        return 1
    print(f"signed flag sets agree: {len(vectors)} vectors")
    return 0


if __name__ == "__main__":
    if sys.argv[1:] == ["make"]:
        make()
    elif len(sys.argv) == 3 and sys.argv[1] == "check":
        sys.exit(check(sys.argv[2]))
    else:
        sys.exit("usage: signed-vectors.py make | check <path to cddl>")
