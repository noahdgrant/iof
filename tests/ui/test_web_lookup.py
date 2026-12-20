"""The lookup plugin's actions on its place in the project (design/lookup.md, "The lookup
plugin"): `try` asks the service about one device and says what IoF would take, and `changed`
marks devices to be asked about at their next check-in. Only a project admin manages groups, so
only one is offered them (IOF-345, IOF-346, IOF-347)."""
import base64
import json
import threading
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

import pytest
from playwright.sync_api import expect

from people import MEMBER, VIEWER


class Service(BaseHTTPRequestHandler):
    """The consumer's service, which knows every device's channel and tier."""

    def do_POST(self):
        self.rfile.read(int(self.headers.get("content-length", "0")))
        body = json.dumps({"fields": {"channel": "beta", "tier": "vip"}}).encode()
        self.send_response(200)
        self.send_header("content-type", "application/json")
        self.send_header("content-length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)

    def log_message(self, *_):
        pass


@pytest.fixture
def lookup_on(seeded, component):
    """The lookup plugin installed, granted the default project as its field source, set up
    for a local service and on, with `channel` a field a plugin sets."""
    service = ThreadingHTTPServer(("127.0.0.1", 0), Service)
    threading.Thread(target=service.serve_forever, daemon=True).start()
    host = f"127.0.0.1:{service.server_address[1]}"
    wasm = component.with_name("iof_plugin_lookup.wasm").read_bytes()
    seeded.api("POST", "/v1/plugins", {"name": "lookup", "component": base64.b64encode(wasm).decode()})
    seeded.api(
        "PUT",
        "/v1/plugins/lookup/grant",
        {
            "projects": ["default"],
            "level": "viewer",
            "storage_bytes": 1 << 20,
            "clock": True,
            "hosts": [host],
            "field_source": {"timeout_ms": 5000, "max_concurrent": 2},
        },
    )
    settings = {
        "url": f"http://{host}/devices",
        "secret": "s3cret",
        "timeout_ms": "2000",
        "refresh_seconds": "3600",
        "retry_seconds": "60",
        "allow_http": "true",
    }
    seeded.api("PUT", "/v1/plugins/lookup/settings", {"settings": settings})
    seeded.api("POST", "/v1/fields", {"on": "device", "name": "channel", "plugin": True, "must_be_known": False})
    seeded.api("PUT", "/v1/plugins/lookup/enabled", {"enabled": True})
    yield seeded
    service.shutdown()


def action(app, name):
    return app.page.get_by_role("region", name=name, exact=True)


def result(app, name):
    return app.page.get_by_role("region", name=f"Result of {name}", exact=True)


@pytest.mark.changes("POST /v1/plugins/{name}/actions/{action}")
def test_a_project_admin_tries_a_device_and_marks_every_device_changed(app, lookup_on):
    app.sign_in(path="p/lookup", heading="lookup")
    main = app.page.get_by_role("main")
    expect(main.get_by_role("heading", level=3)).to_have_text(["changed", "try"])
    app.check("actions")

    tried = action(app, "try")
    tried.get_by_label("Device", exact=True).fill("sensor-1")
    tried.get_by_role("button", name="Run").click()
    expect(app.dialog()).to_contain_text("sensor-1")
    app.confirm("Run")
    shown = result(app, "try")
    # What IoF would take, by field, and what it would ignore.
    expect(shown).to_contain_text("Status200")
    expect(shown).to_contain_text("Takeschannelbeta")
    expect(shown).to_contain_text("Ignoredtier")
    app.check("tried")

    changed = action(app, "changed")
    changed.get_by_label("All", exact=True).check()
    changed.get_by_role("button", name="Run").click()
    app.confirm("Run")
    expect(result(app, "changed")).to_be_visible()
    app.check("changed")
    # The device keeps what it has until it checks in.
    assert lookup_on.api("GET", "/v1/devices/sensor-1").get("fields") in (None, {})


@pytest.mark.parametrize("person", [VIEWER, MEMBER], ids=["viewer", "member"])
def test_one_who_does_not_manage_groups_is_offered_neither(app, lookup_on, person):
    app.sign_in(person=person, path="p/lookup", heading="lookup")
    expect(app.page.get_by_role("main")).to_contain_text("lookup offers nothing you can run here.")
    expect(app.page.get_by_role("navigation", name="Pages").get_by_text("lookup")).to_have_count(0)
