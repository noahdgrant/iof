"""What a person does in the web application (web/), whichever of its pages they are on.
Each area's tests are a file of their own and drive its pages with this; what only one area
has, its own file adds."""
import re

from playwright.sync_api import expect

from people import ADMIN
from watch import at_rest, until

# The rules of WCAG 2.2 level A and AA.
WCAG = ["wcag2a", "wcag2aa", "wcag21a", "wcag21aa", "wcag22aa"]


class App:
    """What a person does in the web application."""

    def __init__(self, page, server, shot, watch, axe):
        self.page, self.server, self.shot, self.watch, self.axe = page, server, shot, watch, axe
        # A page with nobody signed in asks who is, and is answered 401.
        watch.expect_refusal(f"{server.url}/api/session", 401)

    def open(self, path="flags"):
        self.settle()
        self.page.goto(f"{self.server.url}/{path}")

    def sign_in(self, person=ADMIN, path="flags", heading="Flags"):
        """Signs in from the page at `path`, which is then shown under `heading`."""
        self.server.provider.person = person
        self.open(path)
        self.follow_sign_in()
        self.heading(heading)
        self.settle()

    def follow_sign_in(self):
        """Leaves the sign-in page by its link, once its fonts are there: the link shows
        before they are, and leaving then drops them, which counts as trouble."""
        link = self.page.get_by_role("link", name="Sign in")
        expect(link).to_be_visible()
        self.settle()
        link.click()

    def listed(self, heading="Flags", name=None):
        """The page under `heading` has its list, or why not. A page of several lists has the
        one of `name`. Leaving before would drop the request, which counts as trouble."""
        self.heading(heading)
        expect(self.shown(name).or_(self.page.get_by_role("alert"))).to_be_visible()
        self.settle()

    def settle(self):
        self.watch.settle(self.page)

    def until(self, happened, what):
        until(self.page, happened, what)

    def at_rest(self):
        at_rest(self.page)

    def heading(self, name):
        """The page's heading, which its title says too (WCAG 2.4.2)."""
        expect(self.page.get_by_role("heading", level=1, name=name, exact=True)).to_be_visible()
        expect(self.page).to_have_title(f"{name} · IoF")

    def check(self, state, without=(), **options):
        """A screenshot of the page in each theme, no accessibility violation in either, of
        any rule but those `without` names, and no sideways scrolling in a window 320 pixels
        wide (WCAG 1.4.10). `options` are the screenshot's, such as what it covers."""
        self.shot(state, **options)
        for scheme in ("light", "dark"):
            self.page.emulate_media(color_scheme=scheme)
            dark = re.compile(r"\bdark\b")
            html = expect(self.page.locator("html"))
            (html.to_have_class if scheme == "dark" else html.not_to_have_class)(dark)
            self.page.evaluate(self.axe)
            violations = self.page.evaluate(
                """([tags, without]) => axe.run(document, {
                    runOnly: tags, preload: false,
                    rules: Object.fromEntries(without.map(rule => [rule, {enabled: false}])),
                }).then(result =>
                    result.violations.map(v => `${v.id}: ${v.nodes.map(n => n.target).join(", ")}`))""",
                [WCAG, list(without)],
            )
            assert violations == [], f"{state} in {scheme}: {violations}"
        self.page.emulate_media(color_scheme=None)
        wide = self.page.viewport_size
        self.page.set_viewport_size({"width": 320, "height": wide["height"]})
        width = self.page.evaluate("document.documentElement.scrollWidth")
        assert width <= 320, f"{state} scrolls sideways in a narrow window"
        self.page.set_viewport_size(wide)

    def names(self):
        """The names the list shows, in its order: the link of each row's first cell that has
        one, since the flag list's rows start with a box that chooses them."""
        return self.page.locator("tbody tr td:nth-child(1 of :has(a)) a")

    def row(self, name):
        return self.page.locator("tbody tr").filter(has=self.page.get_by_text(name, exact=True))

    def account(self):
        """Who is signed in, and their settings and way out, at the foot of the rail."""
        return self.page.get_by_role("group", name="Account")

    def settings(self):
        """Opens the account menu."""
        self.account().get_by_role("button").click()
        expect(self.page.get_by_role("menu")).to_be_visible()

    def shown(self, name=None):
        """How many of the list the page shows, at its foot: the list of `name`, such as
        "Keys", where the page has several."""
        foot = self.page if name is None else self.page.get_by_role("navigation", name=f"Pages of {name.lower()}")
        return foot.get_by_role("status")

    def open_row(self, name, heading=None):
        """Opens the page of what the row of `name` is, which is then shown under `heading`,
        its name if left out."""
        self.row(name).get_by_role("link", name=name, exact=True).click()
        self.heading(heading or name)
        self.settle()

    def dialog(self):
        return self.page.get_by_role("dialog")

    def button(self, name):
        return self.page.get_by_role("button", name=name, exact=True)

    def change(self, name, change):
        """Asks for a `change` from the menu at the end of the row of `name`."""
        self.button(f"Actions for {name}").click()
        self.page.get_by_role("menuitem", name=change, exact=True).click()
        expect(self.dialog()).to_be_visible()

    def confirm(self, button):
        """Makes the change the open dialog holds, which closes it."""
        self.dialog().get_by_role("button", name=button, exact=True).click()
        expect(self.dialog()).to_have_count(0)

    def installed_log(self, action):
        """The latest entry of `action` in the install's change log: who made it, and its detail."""
        entries = self.server.api("GET", "/v1/install/change-log")["entries"]
        found = next(entry for entry in reversed(entries) if entry["action"] == action)
        return found["by"], found["detail"]

    def logged(self, action):
        """The latest change log entry of `action`: who made it, and its detail."""
        entries = self.server.api("GET", f"/v1/change-log?action={action}&sort=-id&limit=1")["entries"]
        assert entries, f"the change log has no {action}"
        return entries[0]["by"], entries[0]["detail"]

    def id_of(self, person):
        """The ID of `person`, who has signed in before."""
        people = self.server.api("GET", "/v1/people")["people"]
        return next(each["id"] for each in people if each["name"] == person["name"])

    def give(self, person, role, project="default"):
        """Gives `person`, who has signed in before, the `role` in the project: viewer, editor
        or project_admin."""
        self.server.api("PUT", f"/v1/people/{self.id_of(person)}/access", {"role": role}, project=project)
        self.settle()
        self.page.reload()

    def system_admin(self, person):
        """Makes `person`, who has signed in before, a system admin."""
        self.server.api("PUT", f"/v1/people/{self.id_of(person)}/system-admin", {"system_admin": True})
        self.settle()
        self.page.reload()
