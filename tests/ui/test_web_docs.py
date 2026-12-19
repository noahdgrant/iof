"""The Docs page of the web application (design/ui.md, "Guides"): IoF's guides, read by anyone,
signed in or not, and the guides of the plugins the project is granted (IOF-396, IOF-399)."""
import base64
import re
import urllib.parse

from playwright.sync_api import expect


def guide_link(app, title):
    return app.page.get_by_role("link", name=title, exact=True)


def search(app, words):
    app.page.get_by_role("searchbox", name="Search the guides").fill(words)
    expect(app.page.get_by_role("status")).to_contain_text(words)
    app.settle()


def test_anyone_reads_and_searches_the_guides_with_no_request_to_another_host(app, server):
    asked = []
    app.page.on("request", lambda request: asked.append(request.url))

    app.open("docs")
    app.heading("Docs")
    expect(guide_link(app, "Add IoF to an ESP-IDF firmware")).to_be_visible()
    expect(guide_link(app, "OpenFeature flagd")).to_have_attribute("title", "Migrate from OpenFeature flagd")
    expect(app.page.get_by_role("link", name="Sign in")).to_be_visible()
    app.settle()
    app.check("signed-out")

    # A guide, and its link to another guide, which opens here.
    guide_link(app, "Add IoF to an ESP-IDF firmware").click()
    app.heading("Add IoF to an ESP-IDF firmware")
    app.settle()
    app.check("guide")
    app.page.get_by_role("link", name="What every firmware does").first.click()
    app.heading("What every firmware does with IoF")
    expect(app.page).to_have_url(f"{server.url}/docs/firmware")
    app.settle()

    # A search finds a guide by words in its body, and shows where.
    app.open("docs")
    app.heading("Docs")
    search(app, "nvs_flash SDKCONFIG")
    expect(app.page.get_by_role("status")).to_contain_text("1 guide holds every one of")
    expect(guide_link(app, "Add IoF to an ESP-IDF firmware")).to_be_visible()
    expect(app.page.locator("pre").first).to_contain_text("sdkconfig")
    app.check("found")

    elsewhere = [url for url in asked if urllib.parse.urlsplit(url).netloc != urllib.parse.urlsplit(server.url).netloc]
    assert elsewhere == [], "the Docs page asked another host"


def test_the_guides_are_shown_by_group_and_a_search_still_reaches_every_one(app, server):
    asked = []
    app.page.on("request", lambda request: asked.append(request.url))

    app.open("docs")
    app.heading("Docs")
    groups = app.page.get_by_role("main").get_by_role("heading", level=2)
    expect(groups).to_have_text(["Get started", "Firmware", "Run the server", "Migrate"])

    # Where a newcomer begins: three numbered cards, in the order to read them.
    started = app.page.get_by_role("list", name="Get started guides").get_by_role("listitem")
    expect(started).to_have_count(3)
    expect(started.nth(0)).to_contain_text("1 · try-it")
    expect(started.nth(1)).to_contain_text("2 · quickstart")
    expect(started.nth(2)).to_contain_text("3 · install")

    firmware = app.page.get_by_role("list", name="Firmware guides")
    expect(firmware.get_by_role("link", name="Add IoF to a Zephyr application", exact=True)).to_be_visible()
    served = app.page.get_by_role("list", name="Run the server guides")
    expect(served.get_by_role("link", name="Write a connector", exact=True)).to_be_visible()

    # The migrations are one card of links by the tool each leaves, ending with your own.
    tools = app.page.get_by_role("list", name="Migrate guides").get_by_role("link")
    expect(tools).to_have_count(13)
    expect(tools.last).to_have_text("Your own file or table")
    expect(tools.last).to_have_attribute("href", re.compile(r"^/docs/migrate-from-generic(\?|$)"))
    expect(app.page.get_by_role("link", name="Run the hardware tests")).to_have_count(0)
    app.settle()
    app.check("grouped")

    # A search lists its matches across every group, and clearing it brings the groups back.
    search(app, "golioth")
    expect(app.page.get_by_role("status")).to_contain_text("1 guide holds every one of")
    expect(guide_link(app, "Migrate from Golioth")).to_be_visible()
    expect(app.page.get_by_role("main").get_by_text("Migrate", exact=True)).to_be_visible()
    expect(groups).to_have_count(0)
    app.settle()
    app.check("found-across-groups")
    app.page.get_by_role("searchbox", name="Search the guides").fill("")
    expect(groups).to_have_count(4)
    app.settle()

    elsewhere = [url for url in asked if urllib.parse.urlsplit(url).netloc != urllib.parse.urlsplit(server.url).netloc]
    assert elsewhere == [], "the Docs page asked another host"


def test_a_plugins_guide_is_listed_read_and_searched_while_it_is_off_and_gone_once_removed(app, server, component):
    probe = component.with_name("iof_plugin_probe.wasm").read_bytes()
    server.api("POST", "/v1/plugins", {"name": "probe", "component": base64.b64encode(probe).decode()})
    server.api("PUT", "/v1/plugins/probe/grant", {"projects": ["default"]})

    app.sign_in()
    # From here, after signing in with the identity provider, no host but the server is asked.
    asked = []
    app.page.on("request", lambda request: asked.append(request.url))
    app.page.get_by_role("navigation", name="Pages").get_by_role("link", name="Docs").click()
    app.heading("Docs")
    theirs = app.page.get_by_role("heading", name="The project's plugins' guides")
    expect(theirs).to_be_visible()
    expect(app.page.get_by_text("Plugin probe")).to_be_visible()
    app.settle()
    app.check("with-a-plugin")

    guide_link(app, "The probe plugin").click()
    app.heading("The probe plugin")
    expect(app.page.get_by_role("article")).to_contain_text("quasarbloom")
    # Its picture and its link on another host are links, which load nothing.
    article = app.page.get_by_role("article")
    expect(article.get_by_role("link", name="The probe")).to_have_attribute("href", "https://example.com/probe.png")
    expect(article.get_by_role("link", name="Its home")).to_have_attribute("href", "https://example.com/probe")
    expect(article.locator("img")).to_have_count(0)
    app.settle()
    elsewhere = [url for url in asked if urllib.parse.urlsplit(url).netloc != urllib.parse.urlsplit(server.url).netloc]
    assert elsewhere == [], "the plugin's guide asked another host"

    app.open("docs")
    app.heading("Docs")
    search(app, "quasarbloom")
    expect(guide_link(app, "The probe plugin")).to_be_visible()
    expect(app.page.get_by_text("Plugin probe")).to_be_visible()

    server.api("DELETE", "/v1/plugins/probe")
    app.open("docs")
    app.heading("Docs")
    expect(guide_link(app, "Add IoF to an ESP-IDF firmware")).to_be_visible()
    expect(theirs).to_have_count(0)
    expect(guide_link(app, "The probe plugin")).to_have_count(0)
    app.settle()
