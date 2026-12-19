"""The Tasks of design/ui.md and the Tasks column of its Pages table hold to the task tests
(test_web_tasks.py): each task there has its test with the same budget, each test is of a task
there, and each page says which task it serves or why none does yet. Each task has its guide,
docs/task-*.md, titled as the task and shipped by iof-guides, and each such guide is a task's."""
import re

import pytest

import test_web_tasks
from server import REPOSITORY

DESIGN = REPOSITORY / "design/ui.md"
DOCS = REPOSITORY / "docs"
# The guides that ship, each by its name in a `name: "..."` of the list there.
GUIDES = REPOSITORY / "server/iof-guides/src/lib.rs"
# A task's guide, as the Guide column of the Tasks table links to it.
GUIDE_LINK = re.compile(r"\]\(\.\./docs/([^)#]+)\.md\)")
NO_TASK = "No task yet: "


def table(text, heading):
    """The rows of the first table under `heading`, from its header to the first blank line,
    each a list of its cells without the header and the line under it. A cell may hold no |.
    A line of the table that is not a row, or a row with more or fewer cells than its header,
    fails."""
    section = text.split(f"\n### {heading}\n", 1)[1].split("\n### ", 1)[0]
    lines = section.splitlines()
    start = next(at for at, line in enumerate(lines) if line.lstrip().startswith("|"))
    rows = []
    for line in lines[start:]:
        if not line.strip():
            break
        row = line.strip()
        assert row.startswith("|") and row.endswith("|"), f"a line of the table under {heading} is not a row: {line}"
        cells = [cell.strip() for cell in row.strip("|").split("|")]
        assert not rows or len(cells) == len(rows[0]), (
            f"a row of the table under {heading} has {len(cells)} cells, not {len(rows[0])}: {line}"
        )
        rows.append(cells)
    return rows[2:]


def paths(cell):
    """The pages a cell names, each in backticks."""
    return re.findall(r"`([^`]+)`", cell)


def task_tests():
    """Each task test by its name, with the task it is marked with."""
    return {name: test.task for name, test in vars(test_web_tasks).items() if name.startswith("test_") and hasattr(test, "task")}


def written_guides():
    """Each task guide in docs, docs/task-*.md, by its name, with its text."""
    return {path.stem: path.read_text() for path in sorted(DOCS.glob("task-*.md"))}


def shipped_guides():
    """The name of each guide iof-guides ships."""
    return set(re.findall(r'^\s*name: "([^"]+)",$', GUIDES.read_text(), re.M))


def guide_problems(rows, written, shipped):
    """What in the Guide column of the Tasks table `rows` does not hold to the task guides
    `written` in docs, by their name, and the names of the guides that ship, `shipped`."""
    found = []
    named = set()
    for name, *_, guide in rows:
        link = GUIDE_LINK.search(guide)
        if not link:
            found.append(f"the task {name!r} names no guide: link its docs/task-*.md in the Guide column")
            continue
        guide = link.group(1)
        named.add(guide)
        if not guide.startswith("task-"):
            found.append(f"the task {name!r} names docs/{guide}.md, which is not a docs/task-*.md guide")
            continue
        if guide not in written:
            found.append(f"the task {name!r} names the guide docs/{guide}.md, which there is not")
            continue
        title = written[guide].split("\n", 1)[0].removeprefix("# ")
        if title != name:
            found.append(f"the guide docs/{guide}.md is titled {title!r}, not as its task {name!r}")
        if guide not in shipped:
            found.append(f"the guide docs/{guide}.md of the task {name!r} does not ship: add it to GUIDES in server/iof-guides/src/lib.rs")
    for guide in sorted(set(written) - named):
        found.append(f"the guide docs/{guide}.md is of no task in the Tasks table")
    return found


def problems(text, tests, written=None, shipped=None):
    """What in the design `text` does not hold to `tests`, the task tests by their name, and to
    the task guides `written` and `shipped`, those in docs and iof-guides when not given."""
    rows = table(text, "Tasks")
    tasks = {name: (test.strip("`"), int(pages), paths(through)) for name, test, pages, through, _ in rows}
    found = guide_problems(
        rows,
        written_guides() if written is None else written,
        shipped_guides() if shipped is None else shipped,
    )
    for name in sorted({row[0] for row in rows if [each[0] for each in rows].count(row[0]) > 1}):
        found.append(f"the task {name!r} has more than one row")
    for name, (test, pages, through) in tasks.items():
        if len(through) > pages:
            found.append(f"the task {name!r} passes through {len(through)} pages, past its budget of {pages}")
        if test not in tests:
            found.append(f"the task {name!r} names the test {test}, which there is not")
        elif tests[test].name != name:
            found.append(f"the test {test} is of the task {tests[test].name!r}, not {name!r}")
        elif tests[test].pages != pages:
            found.append(f"the task {name!r} has a budget of {pages} pages, and its test {tests[test].pages}")
        elif list(tests[test].through) != through:
            found.append(f"the task {name!r} passes through {', '.join(through)}, and its test {', '.join(tests[test].through)}")
    for test, task in tests.items():
        if task.name not in tasks:
            found.append(f"the test {test} is of the task {task.name!r}, which the Tasks table lacks")
    for page, *_, serves in table(text, "Pages"):
        named = [] if serves.startswith(NO_TASK) else [each.strip() for each in serves.split(";") if each.strip()]
        if not named and not serves.removeprefix(NO_TASK).strip():
            found.append(f"the page {page} serves no task and gives no reason")
        for name in named:
            if name not in tasks:
                found.append(f"the page {page} names the task {name!r}, which the Tasks table lacks")
            elif not set(paths(page)) & set(tasks[name][2]):
                found.append(f"the page {page} names the task {name!r}, which does not pass through it")
        for name, (_, _, through) in tasks.items():
            if set(paths(page)) & set(through) and name not in named:
                found.append(f"the task {name!r} passes through the page {page}, which does not name it")
    return found


def test_the_tasks_and_pages_of_the_design_hold_to_the_task_tests():
    assert problems(DESIGN.read_text(), task_tests()) == []


def test_a_page_that_serves_no_task_and_gives_no_reason_fails():
    text = DESIGN.read_text().replace("| `/projects` |", "| `/beta` | Something new | | |\n| `/projects` |", 1)
    assert problems(text, task_tests()) == ["the page `/beta` serves no task and gives no reason"]


def test_a_task_whose_test_is_gone_fails():
    tests = task_tests()
    del tests["test_freeze_a_flag_from_a_support_case"]
    assert problems(DESIGN.read_text(), tests) == [
        "the task 'Freeze a flag from a support case' names the test test_freeze_a_flag_from_a_support_case, which there is not"
    ]


def test_a_budget_unlike_its_tests_fails():
    text = DESIGN.read_text().replace("| `test_freeze_a_flag_from_a_support_case` | 2 |", "| `test_freeze_a_flag_from_a_support_case` | 3 |", 1)
    assert problems(text, task_tests()) == ["the task 'Freeze a flag from a support case' has a budget of 3 pages, and its test 2"]


def test_a_page_a_task_passes_through_names_it():
    text = DESIGN.read_text()
    row = next(line for line in text.splitlines() if line.startswith("| `/flag-templates` |"))
    text = text.replace(row, row.replace("Turn a template's flags off for a group; ", ""), 1)
    assert problems(text, task_tests()) == [
        "the task \"Turn a template's flags off for a group\" passes through the page `/flag-templates`, which does not name it"
    ]


def test_pages_unlike_its_tests_fail():
    text = DESIGN.read_text().replace("| 2 | `/flags`, `/flag-templates` |", "| 2 | `/flag-templates`, `/flags` |", 1)
    assert problems(text, task_tests()) == [
        "the task \"Turn a template's flags off for a group\" passes through /flag-templates, /flags, and its test /flags, /flag-templates"
    ]


def test_more_pages_than_the_budget_fail():
    text = DESIGN.read_text().replace(
        "| `test_freeze_a_flag_from_a_support_case` | 2 | `/flags`, `/flags/{name}` |",
        "| `test_freeze_a_flag_from_a_support_case` | 2 | `/flags`, `/flags/{name}`, `/change-log` |",
        1,
    )
    assert "the task 'Freeze a flag from a support case' passes through 3 pages, past its budget of 2" in problems(text, task_tests())


def test_a_task_with_two_rows_fails():
    text = DESIGN.read_text()
    row = next(line for line in text.splitlines() if line.startswith("| Freeze a flag from a support case |"))
    text = text.replace(row, f"{row}\n{row}", 1)
    assert problems(text, task_tests()) == ["the task 'Freeze a flag from a support case' has more than one row"]


def test_a_line_of_a_table_that_is_no_row_fails():
    text = DESIGN.read_text().replace("| `/projects` |", "`/beta` is new\n| `/projects` |", 1)
    with pytest.raises(AssertionError, match="a line of the table under Pages is not a row: `/beta` is new"):
        problems(text, task_tests())


def test_an_indented_row_is_read():
    text = DESIGN.read_text().replace("| `/projects` |", "  | `/beta` | Something new | | |\n| `/projects` |", 1)
    assert problems(text, task_tests()) == ["the page `/beta` serves no task and gives no reason"]


def test_a_task_with_no_guide_fails():
    text = DESIGN.read_text()
    row = next(line for line in text.splitlines() if line.startswith("| Add a standing exclusion |"))
    text = text.replace(row, row.rsplit("|", 2)[0] + "| |", 1)
    written = written_guides()
    del written["task-add-a-standing-exclusion"]
    assert problems(text, task_tests(), written=written) == [
        "the task 'Add a standing exclusion' names no guide: link its docs/task-*.md in the Guide column"
    ]


def test_a_guide_that_is_missing_or_does_not_ship_fails():
    written = written_guides()
    del written["task-add-a-standing-exclusion"]
    assert problems(DESIGN.read_text(), task_tests(), written=written) == [
        "the task 'Add a standing exclusion' names the guide docs/task-add-a-standing-exclusion.md, which there is not"
    ]
    shipped = shipped_guides() - {"task-add-a-standing-exclusion"}
    assert problems(DESIGN.read_text(), task_tests(), shipped=shipped) == [
        "the guide docs/task-add-a-standing-exclusion.md of the task 'Add a standing exclusion' does not ship: "
        "add it to GUIDES in server/iof-guides/src/lib.rs"
    ]


def test_a_guide_not_titled_as_its_task_fails():
    written = written_guides()
    written["task-add-a-standing-exclusion"] = "# Exclude a group\n"
    assert problems(DESIGN.read_text(), task_tests(), written=written) == [
        "the guide docs/task-add-a-standing-exclusion.md is titled 'Exclude a group', not as its task 'Add a standing exclusion'"
    ]


def test_a_task_guide_of_no_task_fails():
    written = {**written_guides(), "task-close-a-flag": "# Close a flag\n"}
    assert problems(DESIGN.read_text(), task_tests(), written=written) == [
        "the guide docs/task-close-a-flag.md is of no task in the Tasks table"
    ]



def test_a_guide_that_is_no_task_guide_fails():
    text = DESIGN.read_text().replace("(../docs/task-add-a-standing-exclusion.md)", "(../docs/install.md)", 1)
    assert problems(text, task_tests()) == [
        "the task 'Add a standing exclusion' names docs/install.md, which is not a docs/task-*.md guide",
        "the guide docs/task-add-a-standing-exclusion.md is of no task in the Tasks table",
    ]


def test_a_row_with_a_cell_too_few_fails():
    text = DESIGN.read_text()
    row = next(line for line in text.splitlines() if line.startswith("| Add a standing exclusion |"))
    text = text.replace(row, row.rsplit("|", 2)[0] + "|", 1)
    with pytest.raises(AssertionError, match="a row of the table under Tasks has 4 cells, not 5: [|] Add a standing exclusion"):
        problems(text, task_tests())
