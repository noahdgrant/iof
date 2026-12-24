"""A task done as a person does it (design/ui.md, "Tasks"): from sign-in to the end, with only
what the pages show, through no more pages than the task's budget.

A journey counts each distinct path of the application the browser reaches after sign-in, the
page it lands on included. A change of the query alone, such as a search, is the same page, and
a dialog is no page. It types no URL: it follows links and presses buttons. It types only into
a box that takes free text and that the task declares; every other value it chooses from what
the page offers."""
import re
import urllib.parse

from playwright.sync_api import expect

from people import ADMIN

# The boxes a task may type into when it declares none: what a person names and describes.
FREE_TEXT = ("Name", "Description")


class Task:
    """Marks a test as a task of the Tasks table: its name there, its budget of pages, the pages
    it passes through in their order, as the Pages table names them, and the boxes it types
    into, as in `@Task("Freeze a flag", pages=2, through=["/flags", "/flags/{name}"])`."""

    def __init__(self, name, pages, through, free_text=FREE_TEXT):
        self.name, self.pages, self.through, self.free_text = name, pages, tuple(through), tuple(free_text)

    def __call__(self, test):
        test.task = self
        return test


class Journey:
    """One task through the web application, held to its budget of `pages`."""

    def __init__(self, app, pages, free_text=FREE_TEXT):
        self.app, self.page = app, app.page
        self.pages, self.free_text = pages, tuple(free_text)
        self.visited = []
        self._started = False
        self.page.on("framenavigated", self._reached)

    @classmethod
    def of(cls, app, test):
        """The journey of the task `test` is marked with."""
        return cls(app, test.task.pages, test.task.free_text)

    def went_through(self, through):
        """Fails unless the pages visited are those of `through`, in its order, each named as
        the Pages table names it, with `{name}` for any one part of a path."""
        named = [next((each for each in through if _matches(each, path)), path) for path in self.visited]
        assert named == list(through), f"the task went through {', '.join(self.visited)}, not {', '.join(through)}"

    def _reached(self, frame):
        if not self._started or frame != self.page.main_frame:
            return
        parts = urllib.parse.urlsplit(frame.url)
        if f"{parts.scheme}://{parts.netloc}" != self.app.server.url:
            return
        if parts.path not in self.visited:
            self.visited.append(parts.path)

    def sign_in(self, person=ADMIN):
        """Signs in, which is where every task starts, and lands on the flags."""
        self.app.sign_in(person)
        # From here on a person types no URL.
        self.page.goto = self.app.open = _typed
        self._started = True
        self.visited = [urllib.parse.urlsplit(self.page.url).path]
        return self

    def at(self, heading):
        """The page reached is the one under `heading`, and the task is within its budget."""
        self.app.heading(heading)
        self.app.settle()
        self.held()
        return self

    def held(self):
        """Fails once the task has been through more pages than its budget, naming them."""
        assert len(self.visited) <= self.pages, (
            f"the task went through {len(self.visited)} pages, past its budget of {self.pages}: "
            + ", ".join(self.visited)
        )

    def scope(self):
        """Where a person looks for a control: the open dialog, or else the whole page."""
        dialog = self.app.dialog()
        return dialog if dialog.count() else self.page

    def follow(self, name, within=None):
        """Follows the link of `name` the page shows, in `within` where it is given."""
        (within or self.page).get_by_role("link", name=name, exact=True).click()

    def rail(self, name):
        """Follows the link of `name` in the rail of pages."""
        self.follow(name, within=self.page.get_by_role("navigation", name="Pages"))

    def press(self, name, within=None, opens=False):
        """Presses the button of `name`, in the open dialog when there is one. With `opens` the
        button opens a dialog, which is waited for, so the steps after it look in it."""
        (within or self.scope()).get_by_role("button", name=name, exact=True).click()
        if opens:
            expect(self.app.dialog()).to_be_visible()

    def confirm(self, button):
        """Makes the change the open dialog holds with its button `button`, which closes it."""
        self.app.confirm(button)

    def field(self, label):
        scope = self.scope()
        # A list inside its label has the label's text and its options' as the label, and its
        # label alone as its name.
        box = scope.get_by_label(label, exact=True).or_(scope.get_by_role("combobox", name=label, exact=True))
        expect(box).to_be_visible()
        return box

    def type(self, label, text):
        """Types `text` into the box of `label`, which must take free text and be one the task
        declares. Any other box's value is chosen from what the page offers."""
        box = self.field(label)
        kind = _kind(box)
        assert kind == "a text box", f"{label} takes no free text: it is {kind}, so its value is chosen from what the page offers"
        assert label in self.free_text, (
            f"{label} is not one of the boxes the task may type into ({', '.join(self.free_text)}): "
            "its value is chosen from what the page offers"
        )
        box.fill(text)

    def choose(self, label, option):
        """Chooses `option` from those the field of `label` offers, a list or a box with
        suggestions, without typing it."""
        box = self.field(label)
        # A box takes free text until the page has read what it suggests.
        choosable = self.page.locator("select, [role=combobox], [list], [aria-autocomplete]")
        expect(box.and_(choosable), f"{label} offers nothing to choose from").to_be_visible()
        if _kind(box) == "a list":
            offered = [text.strip() for text in box.locator("option").all_inner_texts()]
            assert option in offered, f"{label} offers no {option}, only: {', '.join(offered)}"
            box.select_option(label=option)
        else:
            box.click()
            suggested = self.page.get_by_role("listbox", name="Suggestions").get_by_role("option")
            expect(suggested.first, f"{label} suggests nothing").to_be_visible()
            offered = suggested.all_inner_texts()
            assert option in offered, f"{label} offers no {option}, only: {', '.join(offered)}"
            suggested.filter(has_text=option).get_by_text(option, exact=True).click()
            expect(box).to_have_value(option)


def _typed(*_, **__):
    raise AssertionError("a task types no URL: it follows the links and buttons the page shows")


def _matches(named, path):
    """Whether `path` is the page `named`, where `{name}` stands for any one part of a path."""
    pattern = re.sub(r"\\\{[^{}]*\\\}", "[^/]+", re.escape(named))
    return re.fullmatch(pattern, path) is not None


def _kind(box):
    """What a field is, as a person sees it: a text box, a list, a box with suggestions or
    another kind of input."""
    tag, kind, role, suggests = box.evaluate(
        "box => [box.tagName.toLowerCase(), box.type, box.getAttribute('role'),"
        " box.hasAttribute('list') || box.hasAttribute('aria-autocomplete')]"
    )
    if tag == "select":
        return "a list"
    if role == "combobox" or suggests:
        return "a box with suggestions"
    if tag == "textarea" or (tag == "input" and kind in ("text", "search")):
        return "a text box"
    return f"a {kind} box" if tag == "input" else f"a {tag}"
