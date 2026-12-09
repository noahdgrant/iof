"""The stylesheet's text colours are legible in both themes: every text token reaches a
contrast of 4.5:1 (WCAG AA) on each background it can sit on. The tokens are read from
style.css itself, so a colour changed there is checked here."""
import colorsys
import pathlib
import re

import pytest

ROOT = pathlib.Path(__file__).resolve().parents[2]
STYLE = ROOT / "server/iof-server/src/ui/style.css"
# The colours of the logo and of the site (docs/assets/NOTICE.md, site/static/style.css), and
# white, which both name. Each is checked below against those two files.
PALETTE = {
    "#24354f", "#3d5170", "#aab3bd", "#d6d9de", "#f6f4ef", "#19c37d", "#0b7048", "#1c1d20",
    "#151618", "#ffffff",
}
# Good, warning and critical are the only colours that come from no palette.
STATUS = {"good", "good-soft", "warn", "warn-soft", "crit", "crit-soft"}
MINIMUM = 4.5

BACKGROUNDS = ["canvas", "surface", "surface-muted", "surface-raised"]
TEXT = ["ink", "ink-muted", "ink-faint", "primary", "good", "warn", "crit"]
# Text on a background of its own: the label of a primary button, and the badges.
ON_OWN = [
    ("on-primary", "primary"),
    ("good", "good-soft"),
    ("warn", "warn-soft"),
    ("crit", "crit-soft"),
    ("ink-muted", "surface-muted"),
]


def tokens(selector):
    """The custom properties of the rule whose selector is `selector`, as written."""
    css = re.sub(r"/\*.*?\*/", "", STYLE.read_text(), flags=re.S)
    block = re.search(re.escape(selector) + r"\s*\{([^{}]*)\}", css)
    assert block, f"style.css has no rule for {selector}"
    return dict(re.findall(r"--([a-z-]+):\s*(#[0-9a-fA-F]{6})\s*;", block.group(1)))


def luminance(colour):
    channels = [int(colour[index : index + 2], 16) / 255 for index in (1, 3, 5)]
    red, green, blue = (c / 12.92 if c <= 0.03928 else ((c + 0.055) / 1.055) ** 2.4 for c in channels)
    return 0.2126 * red + 0.7152 * green + 0.0722 * blue


def contrast(first, second):
    high, low = sorted((luminance(first), luminance(second)), reverse=True)
    return (high + 0.05) / (low + 0.05)


THEMES = {"light": tokens(":root"), "dark": tokens(".dark")}


def test_the_dark_tokens_are_the_same_for_the_class_and_for_the_browsers_preference():
    assert tokens(":root:not(.light)") == THEMES["dark"]


def test_each_theme_defines_every_token():
    assert THEMES["light"].keys() == THEMES["dark"].keys()
    assert {*BACKGROUNDS, *TEXT, "line", "outline", "on-primary", "good-soft", "warn-soft", "crit-soft"} <= THEMES["light"].keys()


def test_the_checker_measures_contrast():
    assert contrast("#000000", "#ffffff") == pytest.approx(21)
    assert contrast("#777777", "#ffffff") == pytest.approx(4.48, abs=0.01)


@pytest.mark.parametrize("theme", THEMES)
@pytest.mark.parametrize("text", TEXT)
@pytest.mark.parametrize("background", BACKGROUNDS)
def test_text_is_legible_on_each_background(theme, text, background):
    colours = THEMES[theme]
    assert contrast(colours[text], colours[background]) >= MINIMUM


@pytest.mark.parametrize("theme", THEMES)
@pytest.mark.parametrize("text,background", ON_OWN)
def test_text_is_legible_on_its_own_background(theme, text, background):
    colours = THEMES[theme]
    assert contrast(colours[text], colours[background]) >= MINIMUM


def test_no_rule_sets_a_colour_of_its_own():
    css = re.sub(r"/\*.*?\*/", "", STYLE.read_text(), flags=re.S)
    outside = re.sub(r"(:root|\.dark)\s*\{[^{}]*\}", "", css)
    outside = re.sub(r"@media[^{]*\{\s*:root:not\(\.light\)\s*\{[^{}]*\}\s*\}", "", outside)
    assert re.findall(r"#[0-9a-fA-F]{3,8}\b|\brgba?\(|\bhsla?\(", outside) == []


def test_the_palette_is_the_logos_and_the_sites():
    named = {
        colour.lower()
        for path in (ROOT / "docs/assets/NOTICE.md", ROOT / "site/static/style.css")
        for colour in re.findall(r"#[0-9a-fA-F]{6}\b", path.read_text())
    }
    assert PALETTE <= named


@pytest.mark.parametrize("theme", THEMES)
def test_every_token_but_the_status_colours_is_in_the_palette(theme):
    outside = {name: colour for name, colour in THEMES[theme].items() if colour not in PALETTE and name not in STATUS}
    assert outside == {}


def test_primary_is_the_logos_green_in_each_theme():
    assert THEMES["light"]["primary"] == "#0b7048"
    assert THEMES["dark"]["primary"] == "#19c37d"


def hue(colour):
    red, green, blue = (int(colour[index : index + 2], 16) / 255 for index in (1, 3, 5))
    return colorsys.rgb_to_hls(red, green, blue)[0] * 360


@pytest.mark.parametrize("theme", THEMES)
def test_good_is_a_different_hue_from_primary(theme):
    """A state that is on must not be mistaken for a primary button or a link."""
    gap = abs(hue(THEMES[theme]["good"]) - hue(THEMES[theme]["primary"]))
    assert min(gap, 360 - gap) >= 60
