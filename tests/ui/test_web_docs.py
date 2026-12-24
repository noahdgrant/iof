"""The Docs page of the web application (design/ui.md, "Guides"): IoF's guides, read by anyone,
signed in or not, and the guides of the plugins the project is granted (IOF-396, IOF-399), and
the release notes beside them (design/ui.md, "Release notes")."""
import base64
import re
import urllib.parse

from playwright.sync_api import expect

# The groups of IoF's guides, in the order the page shows them, and those a newcomer starts from.
GROUPS = [
    "Learn IoF",
    "Operate a fleet",
    "Run the server",
    "Add to firmware",
    "Connect devices",
    "Extend IoF",
    "Migrate",
]
GOALS = GROUPS[:5]
START = "Where do you want to start?"

# The chunk that draws a guide's Mermaid diagrams (web/src/docs/diagram.ts).
DIAGRAM_CHUNK = re.compile(r"/assets/diagram-[^/]*\.js$")


def guide_link(app, title):
    return app.page.get_by_role("link", name=title, exact=True)


def start_title(listed, group):
    """The title of the guide `group` starts with, as the API lists it."""
    return next(guide["title"] for guide in listed["guides"] if guide["name"] == group["start"])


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
    # A guide with no diagram never loads the library that draws one.
    assert not [url for url in asked if DIAGRAM_CHUNK.search(url)], "a guide with no diagram loaded Mermaid"


def test_a_guide_reads_as_documentation_with_its_contents_links_code_and_diagram(app, server):
    asked = []
    app.page.on("request", lambda request: asked.append(request.url))
    app.page.context.grant_permissions(["clipboard-read", "clipboard-write"])

    app.open("docs/quickstart")
    title = "Quickstart: change a device with a flag, with no hardware"
    app.heading(title)
    article = app.page.get_by_role("article")

    # Its Mermaid diagram is drawn, by a chunk of the server's own.
    diagram = article.get_by_role("img", name="How the quickstart's parts connect", exact=True)
    expect(diagram).to_be_visible()
    expect(diagram).to_have_attribute("aria-roledescription", "flowchart")
    expect(diagram.locator("text", has_text="iof-server")).to_have_count(1)
    expect(article.get_by_text("flowchart LR")).to_have_count(0)
    assert [url for url in asked if DIAGRAM_CHUNK.search(url)], "the diagram was drawn by no chunk of the server's"

    # A warning is a callout; code is coloured by its language.
    expect(article.get_by_role("note")).to_contain_text("The keys here are for trying IoF only.")
    # A guide's comments, such as those its commands' test reads, are shown nowhere.
    expect(article).not_to_contain_text("guide-test")
    start = article.locator(".code").filter(has_text="up --build --wait")
    expect(start).to_have_count(1)
    expect(start).to_contain_text("sh")
    expect(start.locator(".tok-cmd", has_text="docker")).to_have_count(1)
    expect(start.locator(".tok-flag", has_text="--build")).to_have_count(1)

    contents = app.page.get_by_role("navigation", name="On this page")
    entries = contents.get_by_role("link")
    expect(entries.first).to_have_text("1. Start it")
    expect(entries.last).to_have_text("Back to top")
    app.settle()
    app.check("quickstart")

    # A click in the contents goes to its section and marks it as the one being read.
    contents.get_by_role("link", name="3. Turn the flag on").click()
    expect(app.page).to_have_url(re.compile(r"/docs/quickstart(\?[^#]*)?#3-turn-the-flag-on$"))
    expect(article.get_by_role("heading", name="3. Turn the flag on")).to_be_in_viewport()
    expect(contents.get_by_role("link", name="3. Turn the flag on")).to_have_attribute("aria-current", "location")
    # Scrolling moves the mark, to the last section at the end of the page.
    app.page.mouse.wheel(0, 100_000)
    expect(contents.get_by_role("link", name="Next")).to_have_attribute("aria-current", "location")
    expect(contents.get_by_role("link", name="3. Turn the flag on")).not_to_have_attribute("aria-current", "location")

    # Each heading links to itself, with a link beside it that is not part of its name.
    watch = article.get_by_role("heading", name="2. Watch the device", exact=True)
    watch.scroll_into_view_if_needed()
    watch.hover()
    article.get_by_role("link", name="Link to 2. Watch the device", exact=True).click()
    expect(app.page).to_have_url(re.compile(r"#2-watch-the-device$"))
    expect(watch).to_be_in_viewport()

    # A code block's button copies its text, and says so until it loses focus or a moment after
    # the pointer leaves it.
    start.get_by_role("button", name="Copy").click()
    expect(start.get_by_role("button", name="Copied")).to_be_focused()
    assert (
        app.page.evaluate("navigator.clipboard.readText()")
        == "docker compose -f samples/quickstart/compose.yaml up --build --wait"
    )
    app.settle()
    app.check("copied")
    app.page.keyboard.press("Tab")
    expect(start.get_by_role("button", name="Copy")).to_be_visible()

    # The plugin guide, with its sections and their parts in the contents.
    app.open("docs/plugins")
    app.heading("Plugins")
    contents = app.page.get_by_role("navigation", name="On this page")
    expect(contents.get_by_role("link", name="Write your own")).to_be_visible()
    expect(contents.get_by_role("link", name="Install from a URL")).to_be_visible()
    app.settle()
    app.check("plugin-guide")

    # On a window narrower than 1100 pixels the guide takes the width, with no contents beside it.
    wide = app.page.viewport_size
    app.page.set_viewport_size({"width": 1000, "height": wide["height"]})
    expect(contents).to_be_hidden()
    app.page.evaluate("window.scrollTo(0, 0)")
    app.check("narrow-guide")
    app.page.set_viewport_size(wide)

    elsewhere = [url for url in asked if urllib.parse.urlsplit(url).netloc != urllib.parse.urlsplit(server.url).netloc]
    assert elsewhere == [], "a guide asked another host"


def centred(app, locator):
    """Whether `locator` is centred in the space beside the rail, to a pixel or two."""
    box = locator.bounding_box()
    main = app.page.locator("main").bounding_box()
    padding = app.page.locator("main").evaluate("main => parseFloat(getComputedStyle(main).paddingLeft)")
    left, right = box["x"] - main["x"] - padding, main["x"] + main["width"] - padding - (box["x"] + box["width"])
    return abs(left - right) <= 2


def test_a_settings_table_keeps_each_name_on_one_line_on_a_laptop(app, server):
    app.page.set_viewport_size({"width": 1366, "height": 768})
    app.sign_in()
    app.open("docs/firmware")
    app.heading("What every firmware does with IoF")
    table = app.page.get_by_role("article").locator("table").filter(has_text="IOF_RECEIVE_BUFFER_SIZE")
    names = table.locator("tbody td:first-child code")
    expect(names.first).to_have_text("IOF_RECEIVE_BUFFER_SIZE")
    # Each name in code is one box on one line: none breaks mid-name.
    lines = names.evaluate_all("codes => codes.map(code => [code.textContent, code.getClientRects().length])")
    assert lines and all(count == 1 for _, count in lines), lines
    # The table needs no scrolling of its own at this width.
    assert table.evaluate("table => table.parentElement.scrollWidth <= table.parentElement.clientWidth")
    assert centred(app, app.page.locator(".docs"))
    app.page.get_by_role("heading", name="Set the settings", exact=True).scroll_into_view_if_needed()
    app.settle()
    app.check("settings-table")


def shown_release(app, version):
    """The notes of `version` alone are shown, and the list beside them marks it."""
    article = app.page.get_by_role("article")
    expect(article.get_by_role("heading", level=1)).to_have_text("Release notes")
    expect(article.get_by_role("heading", level=2)).to_have_text([version])
    expect(article.get_by_role("heading", level=3).first).to_be_visible()
    current = app.page.get_by_role("navigation", name="Releases").locator("a[aria-current]")
    expect(current).to_have_count(1)
    expect(current).to_contain_text(version)


def test_the_release_notes_open_on_the_running_version_and_show_one_release_at_a_time(app, server):
    listed = server.api("GET", "/v1/release-notes")
    running, older = listed["version"], next(r for r in listed["releases"][1:] if r["breaking"])["version"]
    app.page.set_viewport_size({"width": 1366, "height": 768})

    # Anyone may read them, signed in or not.
    app.open("release-notes")
    app.heading("Release notes")
    expect(app.page.get_by_role("link", name="Sign in")).to_be_visible()
    shown_release(app, running)
    app.settle()

    app.sign_in()
    app.page.get_by_role("navigation", name="Pages").get_by_role("link", name="Release notes", exact=True).click()
    app.heading("Release notes")
    expect(app.page).to_have_url(re.compile(r"/release-notes(\?|$)"))
    shown_release(app, running)
    releases = app.page.get_by_role("navigation", name="Releases").get_by_role("link")
    expect(releases).to_have_count(len(listed["releases"]))
    expect(releases.first).to_contain_text("this server")
    app.settle()
    app.check("release-notes")

    # Another release is picked from the list, at an address of its own.
    releases.filter(has_text=older).click()
    expect(app.page).to_have_url(re.compile(rf"/release-notes/{re.escape(older)}(\?|$)"))
    shown_release(app, older)
    expect(app.page.get_by_role("article").get_by_role("heading", level=3).first).to_have_text(re.compile("Breaking changes"))
    app.settle()
    app.check("older-release")

    # A narrow window has a box to choose from in the list's place.
    app.page.set_viewport_size({"width": 390, "height": 844})
    expect(app.page.get_by_role("navigation", name="Releases")).to_be_hidden()
    app.page.get_by_label("Release", exact=True).select_option(running)
    expect(app.page).to_have_url(re.compile(rf"/release-notes/{re.escape(running)}(\?|$)"))
    expect(app.page.get_by_role("article").get_by_role("heading", level=2)).to_have_text([running])
    app.settle()
    app.check("release-notes-narrow")


def test_the_guides_are_shown_by_group_and_a_search_still_reaches_every_one(app, server):
    asked = []
    app.page.on("request", lambda request: asked.append(request.url))
    listed = server.api("GET", "/v1/guides")

    app.open("docs")
    app.heading("Docs")
    headings = app.page.get_by_role("main").get_by_role("heading", level=2)
    expect(headings).to_have_text([START, *GROUPS])

    # Each group's first listed guide is the one to read first, marked so; Migrate has none.
    for group in listed["groups"]:
        guides = app.page.get_by_role("list", name=f"{group['name']} guides", exact=True)
        if group["start"] is None:
            continue
        first = guides.get_by_role("listitem").first
        expect(first).to_contain_text("Start here")
        expect(first.get_by_role("link").first).to_have_text(start_title(listed, group))
        expect(guides.get_by_text("Start here", exact=True)).to_have_count(1)

    firmware = app.page.get_by_role("list", name="Add to firmware guides")
    expect(firmware.get_by_role("link", name="Add IoF to a Zephyr application", exact=True)).to_be_visible()
    connect = app.page.get_by_role("list", name="Connect devices guides")
    expect(connect.get_by_role("link", name="Write a connector", exact=True)).to_be_visible()

    # A guide is listed by its title and its line, never by its file name.
    main = app.page.get_by_role("main")
    for guide in listed["guides"]:
        expect(main.get_by_text(guide["name"], exact=True)).to_have_count(0)
        expect(main.get_by_text(f"{guide['name']}.md")).to_have_count(0)
    expect(main.get_by_text(re.compile(r"\d+ · [a-z0-9-]+"))).to_have_count(0)

    # The migrations are one card of links by the tool each leaves, ending with your own.
    tools = app.page.get_by_role("list", name="Migrate guides").get_by_role("link")
    expect(tools).to_have_count(13)
    expect(tools.last).to_have_text("Your own file or table")
    expect(tools.last).to_have_attribute("href", re.compile(r"^/docs/migrate-from-generic(\?|$)"))
    expect(app.page.get_by_role("link", name="Run the hardware tests")).to_have_count(0)
    app.settle()
    app.check("grouped")

    # On a phone the places to start and each group's list take one column.
    wide = app.page.viewport_size
    app.page.set_viewport_size({"width": 390, "height": wide["height"]})
    app.check("grouped-on-a-phone")
    app.page.set_viewport_size(wide)

    # A search lists its matches across every group, and clearing it brings the groups back.
    search(app, "golioth")
    expect(app.page.get_by_role("status")).to_contain_text("1 guide holds every one of")
    expect(guide_link(app, "Migrate from Golioth")).to_be_visible()
    expect(app.page.get_by_role("main").get_by_text("Migrate", exact=True)).to_be_visible()
    expect(headings).to_have_count(0)
    app.settle()
    app.check("found-across-groups")
    app.page.get_by_role("searchbox", name="Search the guides").fill("")
    expect(headings).to_have_count(1 + len(GROUPS))
    app.settle()

    elsewhere = [url for url in asked if urllib.parse.urlsplit(url).netloc != urllib.parse.urlsplit(server.url).netloc]
    assert elsewhere == [], "the Docs page asked another host"


def test_each_place_to_start_opens_its_groups_start_guide(app, server):
    listed = server.api("GET", "/v1/guides")
    starts = [(group, start_title(listed, group)) for group in listed["groups"] if group["goal"] is not None]
    assert [group["name"] for group, _ in starts] == GOALS

    app.open("docs")
    app.heading("Docs")
    cards = app.page.get_by_role("list", name="Places to start").get_by_role("listitem")
    expect(cards).to_have_count(len(GOALS))
    for at, (group, title) in enumerate(starts):
        expect(cards.nth(at)).to_contain_text(group["name"])
        expect(cards.nth(at)).to_contain_text(group["goal"])
        expect(cards.nth(at).get_by_role("link")).to_have_text(title)
    app.settle()
    app.check("places-to-start")

    for group, title in starts:
        app.open("docs")
        app.heading("Docs")
        card = app.page.get_by_role("list", name="Places to start").get_by_role("listitem").filter(has_text=group["name"])
        # The whole card is the link: a click anywhere on it follows it.
        card.click(position={"x": 12, "y": 12})
        app.heading(title)
        expect(app.page).to_have_url(re.compile(rf"/docs/{re.escape(group['start'])}(\?|$)"))
    app.settle()


def test_the_migrate_line_goes_to_the_migrate_group(app, server):
    app.open("docs")
    app.heading("Docs")
    migrate = app.page.get_by_role("heading", level=2, name="Migrate", exact=True)
    app.page.get_by_role("link", name="Migrate your flags", exact=True).click()
    expect(app.page).to_have_url(re.compile(r"/docs(\?[^#]*)?#group-migrate$"))
    expect(migrate).to_be_in_viewport()
    expect(app.page.get_by_role("list", name="Migrate guides")).to_be_in_viewport()

    # Opened at that link, the page shows the group once the guides are in.
    app.page.goto("about:blank")
    app.open("docs#group-migrate")
    app.heading("Docs")
    expect(migrate).to_be_in_viewport()
    app.settle()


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
