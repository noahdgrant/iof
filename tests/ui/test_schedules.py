"""Rollout schedules: an operator starts a schedule of a flag, sees why it waits, pauses it,
resumes it and stops it."""
import base64
import subprocess

import pytest
from playwright.sync_api import expect

from server import REPOSITORY


@pytest.fixture(scope="session")
def component():
    """The rollout schedules plugin, built as the plugin guide says."""
    workspace = REPOSITORY / "server/plugins"
    subprocess.run(
        ["cargo", "build", "--release", "--target", "wasm32-wasip2", "--locked", "-p", "iof-plugin-rollout-schedules"],
        cwd=workspace,
        check=True,
    )
    return workspace / "target/wasm32-wasip2/release/iof_plugin_rollout_schedules.wasm"


@pytest.fixture
def schedules_on(seeded, component):
    """The plugin installed, granted the default project and turned on, as an install admin
    does it, so the page is offered."""
    seeded.api(
        "POST",
        "/v1/plugins",
        {
            "name": "rollout-schedules",
            "component": base64.b64encode(component.read_bytes()).decode(),
            "memory_bytes": 33_554_432,
            "call_timeout_ms": 60_000,
        },
    )
    seeded.api(
        "PUT",
        "/v1/plugins/rollout-schedules/grant",
        {"projects": ["default"], "role": "operator", "storage_bytes": 1_048_576, "clock": True},
    )
    seeded.api("PUT", "/v1/plugins/rollout-schedules/enabled", {"enabled": True})
    return seeded


# What a schedule says once its wait is over and too few of the step's devices have
# confirmed the flag: sensor-1 holds it on trial, and sensor-2 has confirmed it.
WAITING = "waiting for 90% of the step's 2 devices to confirm the flag, and 1 have"


def waits_for(page, text):
    """The plugin looks at a schedule on its own timer, so the page is read again until it
    says why the schedule waits. The step's wait is two seconds."""
    main = page.get_by_role("main")
    for _ in range(50):
        if text in main.inner_text():
            break
        page.wait_for_timeout(200)
        page.reload()
    expect(main).to_contain_text(text)


def test_schedules(ui, schedules_on):
    ui.sign_in()
    page = ui.page
    main = page.get_by_role("main")
    ui.visit("Schedules", "Rollout schedules")
    expect(main).to_contain_text("No schedules yet.")
    ui.shot("no-schedules")

    page.get_by_label("flag", exact=True).fill("new-ui")
    page.get_by_label("one step a line: percent and wait in seconds").fill("100 2")
    page.get_by_label("share that must confirm, 0 to 100").fill("90")
    page.get_by_label("revert limit in devices (blank for none)").fill("2")
    page.get_by_role("button", name="Review").click()
    ui.confirm("start", "Give the flag new-ui for all devices a schedule of 1 steps.")
    ui.heading("Rollout schedules")
    expect(ui.row("new-ui for all devices")).to_contain_text("running")
    expect(main).to_contain_text("step 1 of 1, at 100%")
    expect(main).to_contain_text("the first step is applied")
    ui.shot("started")
    waits_for(page, WAITING)
    ui.shot("waiting")

    page.get_by_role("button", name="Pause").click()
    ui.confirm("pause", "Pause the schedule of the flag new-ui for all devices.")
    ui.heading("Rollout schedules")
    expect(ui.row("new-ui for all devices")).to_contain_text("paused")
    expect(main).to_contain_text("paused by Ada")
    ui.shot("paused")

    page.get_by_role("button", name="Resume").click()
    ui.confirm("resume", "Resume the schedule of the flag new-ui for all devices")
    ui.heading("Rollout schedules")
    expect(ui.row("new-ui for all devices")).to_contain_text("running")
    expect(main).to_contain_text("resumed by Ada")
    ui.shot("resumed")
    waits_for(page, WAITING)

    page.get_by_role("button", name="Stop").click()
    ui.confirm("stop", "Stop the schedule of the flag new-ui for all devices for good.")
    ui.heading("Rollout schedules")
    expect(ui.row("new-ui for all devices")).to_contain_text("stopped")
    expect(main).to_contain_text("stopped by Ada")
    expect(page.get_by_role("button", name="Pause")).to_have_count(0)
    ui.shot("stopped")
