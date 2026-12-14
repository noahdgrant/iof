"""The fixtures of the browser tests: a server for each test, empty or seeded, a page that
fails the test on any trouble (watch.py), and screenshots of the states the test reaches,
under screenshots/<test>/ in the order they were taken."""
import base64
import os
import pathlib
import re
import shutil
import subprocess

import pytest
from playwright.sync_api import expect

from app import App
from people import ADMIN
from server import CONFIRMED, ON_TRIAL, REPOSITORY, REVERTED, Server
from source import Source
from watch import Watch

SCREENSHOTS = pathlib.Path(__file__).parent / "screenshots"


@pytest.fixture(scope="session")
def browser_context_args(browser_context_args):
    # The server's certificate is from an authority made for the test.
    return {**browser_context_args, "ignore_https_errors": True}


@pytest.fixture
def server(tmp_path):
    running = Server(tmp_path)
    yield running
    running.close()


@pytest.fixture
def seeded(server):
    """Two flags, a group, two devices that have checked in and a script's key."""
    server.api("POST", "/v1/flags", {"name": "new-ui", "description": "The new display"})
    server.api("POST", "/v1/flags", {"name": "fast-boot", "description": "Skip the self test"})
    server.api("POST", "/v1/groups", {"name": "lab"})
    server.api("PUT", "/v1/groups/lab/devices", {"devices": ["sensor-1"]})
    server.api("PUT", "/v1/flags/new-ui/settings/groups/lab", {"value": "on"})
    server.check_in("sensor-1", ["new-ui", "fast-boot"], {"new-ui": ON_TRIAL, "fast-boot": REVERTED})
    server.check_in("sensor-2", ["new-ui"], {"new-ui": CONFIRMED})
    server.api("POST", "/v1/keys", {"name": "ci-script", "kind": "operator", "role": "operator"})
    return server


@pytest.fixture(scope="session")
def component():
    """The example plugin, built as the plugin guide says, with IoF's own beside it."""
    workspace = REPOSITORY / "server/plugins"
    subprocess.run(
        ["cargo", "build", "--release", "--target", "wasm32-wasip2", "--locked"],
        cwd=workspace,
        check=True,
    )
    return workspace / "target/wasm32-wasip2/release/iof_plugin_example.wasm"


@pytest.fixture
def source(tmp_path, server):
    """Publishes plugins with the certificate the server was told to trust."""
    running = Source(tmp_path)
    yield running
    running.close()


@pytest.fixture
def schedules_on(seeded, component):
    """The plugin installed, granted the default project and turned on, as an install admin
    does it, so the page is offered."""
    seeded.api(
        "POST",
        "/v1/plugins",
        {
            "name": "rollout-schedules",
            "component": base64.b64encode(component.with_name("iof_plugin_rollout_schedules.wasm").read_bytes()).decode(),
        },
    )
    seeded.api(
        "PUT",
        "/v1/plugins/rollout-schedules/grant",
        {"projects": ["default"], "role": "operator", "storage_bytes": 1_048_576, "clock": True},
    )
    seeded.api("PUT", "/v1/plugins/rollout-schedules/enabled", {"enabled": True})
    return seeded


@pytest.fixture
def watch(context, server):
    return Watch(context, hosts=[server.url, server.provider.issuer])


@pytest.fixture
def page(context, watch):
    context.set_default_timeout(10_000)
    expect.set_options(timeout=10_000)
    yield context.new_page()
    assert watch.problems == [], "the browser had trouble"


@pytest.fixture
def shot(page, request):
    """Saves screenshots of the whole page in light and in dark, named for the state it shows."""
    directory = SCREENSHOTS / re.sub(r"[^A-Za-z0-9_-]+", "-", request.node.name).strip("-")
    shutil.rmtree(directory, ignore_errors=True)
    taken = []

    def take(state, **options):
        """One picture in each theme, light then dark, for the browser's own preference."""
        taken.append(state)
        directory.mkdir(parents=True, exist_ok=True)
        for scheme in ("light", "dark"):
            page.emulate_media(color_scheme=scheme)
            page.screenshot(path=directory / f"{len(taken):02}-{state}-{scheme}.png", full_page=True, **options)
        page.emulate_media(color_scheme=None)

    return take


class Browser:
    """What a person does in the UI: sign in, go to a page, confirm a change."""

    def __init__(self, page, server, shot, watch):
        self.page, self.server, self.shot, self.watch = page, server, shot, watch

    def sign_in(self, person=ADMIN):
        self.server.provider.person = person
        self.page.goto(f"{self.server.url}/ui/sign-in")
        self.page.get_by_role("link", name="Sign in").click()
        self.heading("Flags")
        # Signing in lands on the web application; these pages are the server's own.
        self.watch.settle(self.page)
        self.page.goto(f"{self.server.url}/ui/flags")
        self.heading("Flags")

    def heading(self, name):
        expect(self.page.get_by_role("heading", level=1, name=name, exact=True)).to_be_visible()

    def visit(self, link, heading=None):
        """Follows the navigation's link."""
        self.page.get_by_role("navigation").get_by_role("link", name=link, exact=True).click()
        self.heading(heading or link)

    def row(self, text):
        """The table row with a cell that holds exactly `text`."""
        return self.page.locator("tbody tr").filter(has=self.page.get_by_text(text, exact=True))

    def confirm(self, state, *says):
        """The page between a form and its change: it says what the change does, and only
        its button makes it."""
        self.heading("Confirm the change")
        for text in says:
            expect(self.page.get_by_role("main")).to_contain_text(text)
        self.shot(f"{state}-confirm")
        self.page.get_by_role("button", name="Confirm").click()


@pytest.fixture(scope="session")
def axe():
    """The source of axe-core, which the web application's packages hold."""
    program = os.environ.get("IOF_AXE")
    if not program:
        raise RuntimeError("IOF_AXE names no axe-core; run the tests with scripts/check.sh ui")
    return pathlib.Path(program).read_text()


@pytest.fixture
def app(page, server, shot, watch, axe):
    return App(page, server, shot, watch, axe)


@pytest.fixture
def ui(page, server, shot, watch):
    return Browser(page, server, shot, watch)
