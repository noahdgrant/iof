"""Plugins from a repository's releases: an install admin installs one as
github:owner/repo@version, and updates it to the newest release with its button. A stand-in
answers for GitHub, so no test reaches it."""
import pytest
from playwright.sync_api import expect

from server import Server
from source import Forge, Publisher
from test_plugins import component, open_plugins, source  # noqa: F401, the fixtures


@pytest.fixture
def forge(tmp_path):
    running = Forge(tmp_path)
    yield running
    running.close()


@pytest.fixture
def server(tmp_path, forge):
    """A server whose calls to GitHub reach `forge`."""
    running = Server(tmp_path, {"HTTPS_PROXY": forge.url, "NO_PROXY": "127.0.0.1,localhost"})
    yield running
    running.close()


def test_plugins_from_a_release(ui, seeded, component, source, forge):
    open_plugins(ui, seeded)
    page = ui.page
    main = page.get_by_role("main")
    acme = Publisher()
    page.get_by_label("publisher name").fill("acme")
    page.get_by_label("publisher key").fill(acme.key)
    page.get_by_role("button", name="Add").click()
    ui.confirm("publisher-add", acme.fingerprint)

    built = component.read_bytes()

    def release(version):
        signature = acme.sign(built, "example", version)
        forge.release(source, "acme/watch", version, "example", built, signature)

    release("1.0.0")
    page.get_by_label("URL", exact=True).fill("github:acme/watch@1.0.0")
    ui.shot("release-filled-in")
    page.get_by_role("button", name="Review").click()
    ui.confirm("release-install", "from github:acme/watch@1.0.0")
    ui.heading("Plugins")
    expect(ui.row("example")).to_contain_text("signed by acme, version 1.0.0")
    ui.shot("release-installed")
    page.get_by_role("link", name="example", exact=True).click()
    expect(main).to_contain_text("Installed from github:acme/watch@1.0.0; signed by acme, version 1.0.0")
    expect(page.get_by_role("button", name="Update")).to_be_visible()
    expect(page.get_by_label("new publisher's fingerprint")).to_be_visible()
    ui.shot("release-installed-plugin")

    release("1.1.0")
    page.get_by_role("button", name="Update").click()
    ui.confirm("update", "example")
    expect(main).to_contain_text("Installed from github:acme/watch@1.1.0; signed by acme, version 1.1.0")
    ui.shot("updated")
