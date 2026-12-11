"""Moving and retiring a flag on the Flags page, and the Stale flags page (IOF-264, IOF-267)."""

from playwright.sync_api import expect


def lifecycle(ui, flag):
    details = ui.row(flag).locator("details").filter(has=ui.page.locator("summary:text-is('Lifecycle')"))
    details.locator("summary").click()
    return details


def test_a_flag_is_marked_found_stale_and_retired(ui, seeded, watch):
    ui.sign_in()
    page = ui.page

    details = lifecycle(ui, "fast-boot")
    details.get_by_label("Lifecycle state").select_option("made_default")
    ui.shot("lifecycle-open")
    details.get_by_role("button", name="Change state").click()
    ui.confirm("made-default", "Move fast-boot to made default.")
    ui.heading("Flags")
    expect(ui.row("fast-boot")).to_contain_text("made default")
    ui.shot("marked")

    ui.visit("Stale flags")
    ui.shot("report")
    page.get_by_label("days made default").fill("0")
    page.get_by_role("button", name="Report").click()
    expect(ui.row("fast-boot")).to_contain_text("days made default")
    expect(ui.row("new-ui")).not_to_contain_text("days made default")
    ui.shot("stale")

    ui.visit("Flags")
    details = lifecycle(ui, "new-ui")
    details.get_by_label("Lifecycle state").select_option("deprecated")
    details.get_by_role("button", name="Change state").click()
    ui.confirm("deprecate", "Move new-ui to deprecated.")
    ui.heading("Flags")
    expect(ui.row("new-ui")).to_contain_text("deprecated")
    ui.shot("deprecated")

    # Both devices that declare new-ui run it, on 1.4.0; the one that declares fast-boot
    # reverted it.
    ui.visit("Stale flags")
    page.get_by_label("on at least %").fill("100")
    page.get_by_role("button", name="Report").click()
    expect(ui.row("new-ui")).to_contain_text("on at least %")
    expect(ui.row("fast-boot")).not_to_contain_text("on at least %")
    page.get_by_label("not declared from version").fill("1.5.0")
    page.get_by_role("button", name="Report").click()
    expect(ui.row("new-ui")).to_contain_text("not declared from version")
    expect(ui.row("fast-boot")).to_contain_text("not declared from version")
    ui.shot("stale-share-and-version")

    ui.visit("Flags")
    details = lifecycle(ui, "new-ui")
    details.get_by_role("button", name="Retire").click()
    watch.expect_refusal(f"{ui.server.url}/ui/flags/new-ui/change", 409)
    ui.confirm("retire-declared", "It is refused while any device still declares it.")
    ui.heading("Not done")
    expect(page.get_by_role("main")).to_contain_text(
        '2 devices still report declaring the flag "new-ui", on firmware 1.4.0 (2)'
    )
    ui.shot("retire-refused")

    ui.visit("Flags")
    details = lifecycle(ui, "fast-boot")
    details.get_by_label("even if devices still declare it").check()
    details.get_by_role("button", name="Retire").click()
    ui.confirm("retire", "Retire fast-boot for good", "Devices that still declare it turn it off.")
    ui.heading("Flags")
    expect(ui.row("fast-boot")).to_contain_text("retired")
    expect(ui.row("fast-boot").get_by_role("button", name="Kill")).to_have_count(0)
    ui.shot("retired")

    new = page.locator("form").filter(has=page.get_by_label("description", exact=True))
    new.get_by_label("name", exact=True).fill("fast-boot")
    new.get_by_role("button", name="Review").click()
    watch.expect_refusal(f"{ui.server.url}/ui/change", 409)
    ui.confirm("create-retired-name", "Create the flag fast-boot.")
    ui.heading("Not done")
    expect(page.get_by_role("main")).to_contain_text(
        'the name "fast-boot" is retired and is never used again in this project'
    )
    ui.shot("retired-name-refused")
