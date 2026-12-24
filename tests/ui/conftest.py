"""The fixtures of the browser tests: a server for each test, empty or seeded, a page that
fails the test on any trouble (watch.py), and screenshots of the states the test reaches,
under screenshots/<file>/<test>/ in the order they were taken. The tests run side by side
(scripts/checks/ui/run), so what a test makes is its own or its worker's."""
import base64
import os
import pathlib
import re
import shutil
import urllib.parse

import pytest
from playwright.sync_api import expect

import routes
from app import App
from server import CONFIRMED, ON_TRIAL, REVERTED, Server
from source import Source
from watch import Watch

SCREENSHOTS = pathlib.Path(__file__).parent / "screenshots"


def pytest_configure(config):
    """Gives each worker a folder of its own for the pictures of failed tests:
    pytest-playwright empties that folder as each worker starts."""
    worker = os.environ.get("PYTEST_XDIST_WORKER")
    if worker:
        config.option.output = str(pathlib.Path(config.option.output) / worker)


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
    server.api("POST", "/v1/keys", {"name": "ci-script", "kind": "operator", "role": "editor"})
    return server


@pytest.fixture(scope="session")
def component():
    """The example plugin, built as the plugin guide says, with IoF's own beside it."""
    plugins = os.environ.get("IOF_PLUGINS")
    if not plugins:
        raise RuntimeError("IOF_PLUGINS names no folder of plugins; run the tests with scripts/check.sh ui")
    return pathlib.Path(plugins) / "iof_plugin_example.wasm"


@pytest.fixture
def source(tmp_path, server):
    """Publishes plugins with the certificate the server was told to trust."""
    running = Source(tmp_path)
    yield running
    running.close()


def turn_on_schedules(server, component):
    """Installs the rollout schedules plugin, grants it the default project and turns it on,
    as a system admin does it."""
    server.api(
        "POST",
        "/v1/plugins",
        {
            "name": "rollout-schedules",
            "component": base64.b64encode(component.with_name("iof_plugin_rollout_schedules.wasm").read_bytes()).decode(),
        },
    )
    server.api(
        "PUT",
        "/v1/plugins/rollout-schedules/grant",
        {"projects": ["default"], "role": "project_admin", "storage_bytes": 1_048_576, "clock": True},
    )
    server.api("PUT", "/v1/plugins/rollout-schedules/enabled", {"enabled": True})


@pytest.fixture
def schedules_on(seeded, component):
    """The plugin on, so the page is offered."""
    turn_on_schedules(seeded, component)
    return seeded


@pytest.fixture
def watch(context, server):
    return Watch(context, hosts=[server.url, server.provider.issuer])


@pytest.fixture(autouse=True)
def changes_made(request):
    """Holds a test marked `changes` to its word (routes.py): the browser made a change with
    each route the mark names, and the server accepted it."""
    named = routes.marked(request.function)
    if not named:
        yield
        return
    made = []
    request.getfixturevalue("context").on("response", lambda response: made.append(response))
    yield
    accepted = [
        (response.request.method, urllib.parse.urlsplit(response.url).path) for response in made if response.ok
    ]
    missing = [route for route in named if not any(routes.answers(route, *each) for each in accepted)]
    assert missing == [], "the test is marked with routes its browser made no change with"


@pytest.fixture
def page(context, watch):
    context.set_default_timeout(10_000)
    expect.set_options(timeout=10_000)
    yield context.new_page()
    assert watch.problems == [], "the browser had trouble"


@pytest.fixture
def shot(page, request):
    """Saves screenshots of the whole page in light and in dark, named for the state it shows."""
    directory = SCREENSHOTS / request.path.stem / re.sub(r"[^A-Za-z0-9_-]+", "-", request.node.name).strip("-")
    shutil.rmtree(directory, ignore_errors=True)
    taken = []

    def take(state, **options):
        """One picture in each theme, light then dark, for the browser's own preference."""
        taken.append(state)
        directory.mkdir(parents=True, exist_ok=True)
        for scheme in ("light", "dark"):
            page.emulate_media(color_scheme=scheme)
            # Chromium takes either under a second or some 13 s, and up to 20 s on a busy machine,
            # to capture a page as tall as the release notes. The page is ready by then, so the
            # wait says nothing about it.
            page.screenshot(
                path=directory / f"{len(taken):02}-{state}-{scheme}.png", full_page=True, timeout=60_000, **options
            )
        page.emulate_media(color_scheme=None)

    return take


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
