"""What a change to a flag does to devices, as its confirmation and the rules say it (#498,
IOF-320, design/ui.md "Changes and confirmation"), and IoF's own combobox, which suggests
what to type in place of the browser's `<datalist>`. The counts are the server's, from the
same counting as an import's; these tests hold the page to what the server answers."""
import pytest
from playwright.sync_api import expect

from app import App
from people import ADMIN, VIEWER

LATER = "About 10% of devices that check in later get it."


def does(on, off):
    """What a confirmation says a change does, as the page words it."""
    if on == 0 and off == 0:
        return "No device changes at its next check-in."
    word = lambda count: f"{count} device" if count == 1 else f"{count} devices"
    when = "at its next check-in" if on + off == 1 else "at their next check-in"
    if off == 0:
        return f"Turns it on for {word(on)} and off for none {when}."
    if on == 0:
        return f"Turns it off for {word(off)} and on for none {when}."
    return f"Turns it on for {word(on)} and off for {word(off)} {when}."


class Impact(App):
    def open_flag(self, name, **options):
        self.sign_in(path=f"flags/{name}", heading=name, **options)

    def rule(self, title):
        heading = self.page.get_by_role("heading", level=3, name=title, exact=True)
        return self.page.get_by_role("main").locator("ol > li").filter(has=heading)

    def preview(self, change):
        return self.server.api("POST", "/v1/flags/rollout/preview", change)


@pytest.fixture
def app(page, server, shot, watch, axe):
    return Impact(page, server, shot, watch, axe)


@pytest.fixture
def fleet(server):
    """The fleet the web UI was tried with, made smaller: 20 devices that declare `rollout`,
    which is at 0% for all devices. The group lab holds d01 to d04 and oslo d04 to d10, so the
    setting for all devices decides for the other 10."""
    server.api("POST", "/v1/flags", {"name": "rollout"})
    for number in range(1, 21):
        server.check_in(f"d{number:02}", ["rollout"], {})
    for group, members in [("lab", range(1, 5)), ("oslo", range(4, 11))]:
        server.api("POST", "/v1/groups", {"name": group})
        server.api("PUT", f"/v1/groups/{group}/devices", {"devices": [f"d{number:02}" for number in members]})
    server.api("PUT", "/v1/flags/rollout/settings/all", {"value": "0%"})
    return server


@pytest.mark.changes("PUT /v1/flags/{name}/settings/groups/{group}", "PUT /v1/flags/{name}/settings/all")
def test_a_confirmation_counts_the_devices_a_change_turns_on_and_off(app, fleet):
    app.open_flag("rollout")
    dialog, groups = app.page.get_by_role("dialog"), app.rule("Device groups")

    # At 0% the flag is off for all, so a group set to off changes none of its 7 devices.
    app.button("Add group").click()
    dialog.get_by_label("Group", exact=True).fill("oslo")
    dialog.get_by_label("off", exact=True).check()
    expect(dialog).to_contain_text(does(0, 0))
    expect(dialog).not_to_contain_text("Reaches")
    app.check("changes-no-device")
    app.confirm("Add group")
    by, logged = app.logged("set_setting")
    assert (by, logged) == ("Ada Admin", {"flag": "rollout", "scope": "group", "group": "oslo", "value": "off"})

    # Lab turns it on for its devices but d04, which oslo keeps off.
    app.button("Add group").click()
    dialog.get_by_label("Group", exact=True).fill("lab")
    expect(dialog).to_contain_text(does(3, 0))
    app.confirm("Add group")
    assert app.logged("set_setting")[1]["value"] == "on"
    # A group's row gives its size, which is not how many it turns on.
    expect(groups).to_contain_text("4 devices in the group")
    expect(groups).to_contain_text("7 devices in the group")
    expect(groups).not_to_contain_text("checked in")

    # 10% picks among the 10 devices no group decides for, and turns on those it picks.
    previewed = app.preview({"change": "set", "value": "10%"})
    picked = previewed["picked"]
    assert picked["devices"] == 10
    assert previewed["effect"]["turns_on"] == picked["in"]
    app.button("Change the share of all devices, now 0%").click()
    dialog.get_by_label("Share of all devices, in percent").fill("10")
    says = f"Picks {picked['in']} of the 10 remaining devices IoF knows now. {LATER}"
    expect(dialog).to_contain_text(says)
    expect(dialog).to_contain_text(does(picked["in"], 0))
    app.check("rollout-picks")
    app.confirm("Set to 10%")
    assert app.logged("set_setting")[1] == {"flag": "rollout", "scope": "all", "value": "10%"}
    rollouts = app.server.api("GET", "/v1/flags/rollout")["rollouts"]
    assert rollouts["all_devices"] == picked
    expect(app.rule("All devices")).to_contain_text(says)
    app.check("rules-picks")

    # Disabling turns it off for every device it is on for, those lab turns on included.
    app.button("Disable").click()
    expect(dialog).to_contain_text(does(0, 3 + picked["in"]))
    app.confirm("Disable")
    assert app.logged("disable_flag")[1]["flag"] == "rollout"


def test_a_person_limited_to_a_group_is_told_what_its_change_does(app, fleet):
    app.sign_in(VIEWER)
    app.limit(VIEWER, {"role": "operator", "groups": ["lab"], "own_flags": False})
    app.settle()
    app.open("flags/rollout")
    app.heading("rollout")

    app.button("Add group").click()
    app.page.get_by_role("dialog").get_by_label("Group", exact=True).fill("lab")
    expect(app.page.get_by_role("dialog")).to_contain_text(does(4, 0))
    app.check("limited-does")
    app.confirm("Add group")
    assert app.logged("set_setting") == ("Vic Viewer", {"flag": "rollout", "scope": "group", "group": "lab", "value": "on"})


def test_the_rail_names_an_install_admin_as_one(app, fleet):
    app.sign_in()
    expect(app.account()).to_contain_text("Ada Admin (admin)")
    app.install_admin(ADMIN)
    expect(app.account()).to_contain_text("Ada Admin (install admin; admin in this project)")
    app.check("install-admin")


def test_the_suggestions_are_a_list_of_iofs_own_under_their_field(app, fleet):
    for name in ["site-a", "site-b", "site-c"]:
        app.server.api("POST", "/v1/groups", {"name": name})
    app.open_flag("rollout")
    app.button("Add group").click()
    dialog = app.page.get_by_role("dialog")
    box = dialog.get_by_role("combobox", name="Group", exact=True)
    # What is typed on the way to a group's name names none, and its preview says so.
    app.watch.expect_refusal(f"{app.server.url}/api/v1/flags/rollout/preview", 404)
    options = dialog.get_by_role("option")

    expect(box).to_have_attribute("aria-expanded", "false")
    box.press_sequentially("si")
    expect(options).to_have_text(["site-a", "site-b", "site-c"])
    expect(box).to_have_attribute("aria-expanded", "true")
    listbox = dialog.get_by_role("listbox")
    expect(box).to_have_attribute("aria-controls", listbox.get_attribute("id"))
    # It opens under its field, as wide as it.
    field, under = box.bounding_box(), listbox.bounding_box()
    assert under["y"] >= field["y"] + field["height"] and under["y"] - (field["y"] + field["height"]) < 12
    assert abs(under["x"] - field["x"]) < 1
    app.check("combobox-open")

    # The arrows move through the choices, which a screen reader is told of as the box's own.
    box.press("ArrowDown")
    box.press("ArrowDown")
    chosen = dialog.locator("[role=option][aria-selected=true]")
    expect(chosen).to_have_text("site-b")
    expect(box).to_have_attribute("aria-activedescendant", chosen.get_attribute("id"))
    box.press("ArrowUp")
    box.press("ArrowUp")
    expect(chosen).to_have_text("site-c")

    # Typing filters them.
    box.fill("c")
    expect(options).to_have_text(["site-c"])
    # With off chosen the dialog takes something away, and Enter in a field leads to
    # Cancel: not the Enter that picks a choice.
    dialog.get_by_label("off", exact=True).check()
    box.fill("si")
    expect(options).to_have_count(3)

    # Escape closes the list and not the dialog; Enter picks the choice and not the form.
    box.press("Escape")
    expect(options).to_have_count(0)
    expect(dialog).to_be_visible()
    box.press("ArrowDown")
    box.press("Enter")
    expect(box).to_have_value("site-a")
    expect(options).to_have_count(0)
    expect(dialog).to_be_visible()
    expect(box).to_be_focused()
    box.press("Escape")
    expect(dialog).to_have_count(0)
