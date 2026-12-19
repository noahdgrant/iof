"""The journey of the task tests (journey.py) fails as it says it does: past its budget of
pages, naming them, when a page is put in a task's way, and when a task types a value it
should choose or chooses one the page does not offer."""
import pytest
from playwright.sync_api import expect

import test_web_tasks
from journey import Journey
# The fixture schedule_template is the task's own.
from test_web_tasks import freeze, roll_out_with_a_schedule_template, schedule_template  # noqa: F401

FREEZE = test_web_tasks.test_freeze_a_flag_from_a_support_case.task


def test_a_task_past_its_budget_fails_naming_its_pages(app, seeded):
    journey = Journey(app, pages=FREEZE.pages - 1, free_text=FREEZE.free_text)

    with pytest.raises(AssertionError) as failed:
        freeze(journey, "new-ui")

    assert f"through 2 pages, past its budget of {FREEZE.pages - 1}: /flags, /flags/new-ui" in str(failed.value)


def test_a_page_put_before_the_freeze_fails_its_budget(app, seeded):
    def detour(journey):
        # The freeze is moved behind another page.
        journey.rail("Change log")
        journey.at("Change log")

    with pytest.raises(AssertionError) as failed:
        freeze(Journey.of(app, test_web_tasks.test_freeze_a_flag_from_a_support_case), "new-ui", detour=detour)

    assert f"past its budget of {FREEZE.pages}: /flags, /flags/new-ui, /change-log" in str(failed.value)


def test_a_schedule_created_away_from_the_flags_page_fails_its_budget(app, schedule_template):
    task = test_web_tasks.test_roll_out_a_templates_flags_by_a_schedule_template

    def detour(journey):
        # The form that creates the schedule is no longer on the flag's page.
        journey.rail("Rollout schedules")
        journey.at("Rollout schedules")

    with pytest.raises(AssertionError) as failed:
        roll_out_with_a_schedule_template(Journey.of(app, task), detour=detour)

    assert f"past its budget of {task.task.pages}: /flags, /flag-templates, /flags/radio, /schedules" in str(failed.value)


@pytest.fixture
def started(app, seeded):
    """A journey signed in on the flag new-ui's page, which may type only a name. The group
    field has no setting of new-ui yet."""
    seeded.api("POST", "/v1/groups", {"name": "field"})
    journey = Journey(app, pages=2, free_text=["Name"])
    journey.sign_in().at("Flags")
    journey.follow("new-ui", within=app.page.get_by_role("main"))
    return journey.at("new-ui")


def test_a_value_the_page_offers_is_not_typed(started):
    app = started.app
    bar = app.page.get_by_role("region", name="Reach")

    started.press("Turn on for a group", within=bar, opens=True)
    with pytest.raises(AssertionError, match="Group takes no free text: it is a box with suggestions"):
        started.type("Group", "field")
    started.press("Cancel")
    expect(app.dialog()).to_have_count(0)

    started.press("Turn on for a percentage", within=bar, opens=True)
    with pytest.raises(AssertionError, match="Share of all devices, in percent takes no free text: it is a number box"):
        started.type("Share of all devices, in percent", "25")
    started.press("Cancel")
    expect(app.dialog()).to_have_count(0)


def test_only_the_boxes_the_task_declares_are_typed_into(started):
    started.rail("Flags")
    started.at("Flags")
    started.press("Create", opens=True)
    started.type("Name", "radio")
    expect(started.field("Name")).to_have_value("radio")

    started.press("Add firmware")
    with pytest.raises(AssertionError, match=r"Version is not one of the boxes the task may type into \(Name\)"):
        started.type("Version", "2.0.0")
    expect(started.field("Version")).to_have_value("")


def test_a_choice_the_page_does_not_offer_fails(started):
    app = started.app
    bar = app.page.get_by_role("region", name="Reach")

    started.press("Turn on for a group", within=bar, opens=True)
    with pytest.raises(AssertionError, match="Group offers no testers, only: field"):
        started.choose("Group", "testers")
    started.press("Cancel")

    started.rail("Flags")
    started.at("Flags")
    started.press("Create", opens=True)
    started.press("Add firmware")
    with pytest.raises(AssertionError, match="Kind offers no Nightly, only: Version, Range"):
        started.choose("Kind", "Nightly")
    started.choose("Kind", "Range")
    expect(started.field("Lowest")).to_be_visible()


def test_a_task_types_no_url(started):
    with pytest.raises(AssertionError, match="a task types no URL"):
        started.page.goto(f"{started.app.server.url}/flags/fast-boot")
    with pytest.raises(AssertionError, match="a task types no URL"):
        started.app.open("flags/fast-boot")
    assert started.visited == ["/flags", "/flags/new-ui"]


def test_a_task_through_other_pages_than_it_says_fails(started):
    started.went_through(["/flags", "/flags/{name}"])
    with pytest.raises(AssertionError, match="went through /flags, /flags/new-ui, not /flags, /flag-templates"):
        started.went_through(["/flags", "/flag-templates"])
