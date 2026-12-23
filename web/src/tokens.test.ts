/** The colour tokens of styles.css are legible in both themes (IOF-322): every text token
 * reaches a contrast of 4.5:1 (WCAG AA) on each background it can sit on. */
import { readFileSync } from "node:fs";
import { describe, expect, it } from "vitest";

const read = (path: string) => readFileSync(new URL(path, import.meta.url), "utf8");
const css = read("./styles.css").replace(/\/\*.*?\*\//gs, "");

/** The custom properties of the rule whose selector is `selector`. */
function tokens(selector: string): Record<string, string> {
  const block = new RegExp(`(?:^|\\n)${selector.replace(".", "\\.")} \\{([^{}]*)\\}`).exec(css);
  if (!block) throw new Error(`styles.css has no rule for ${selector}`);
  return Object.fromEntries([...block[1]!.matchAll(/--([a-z-]+):\s*(#[0-9a-f]{6});/g)].map((m) => [m[1], m[2]]));
}

function luminance(colour: string): number {
  const [red, green, blue] = [1, 3, 5].map((at) => {
    const c = parseInt(colour.slice(at, at + 2), 16) / 255;
    return c <= 0.03928 ? c / 12.92 : ((c + 0.055) / 1.055) ** 2.4;
  });
  return 0.2126 * red! + 0.7152 * green! + 0.0722 * blue!;
}

function contrast(first: string, second: string): number {
  const [low, high] = [luminance(first), luminance(second)].sort((a, b) => a - b);
  return (high! + 0.05) / (low! + 0.05);
}

/** The angle of `colour` on the colour wheel. */
function hue(colour: string): number {
  const [red, green, blue] = [1, 3, 5].map((at) => parseInt(colour.slice(at, at + 2), 16));
  const angle = Math.atan2(Math.sqrt(3) * (green! - blue!), 2 * red! - green! - blue!);
  return ((angle * 180) / Math.PI + 360) % 360;
}

const themes = { light: tokens(":root"), dark: tokens(".dark") };
const BACKGROUNDS = ["canvas", "surface", "surface-muted", "surface-raised", "code-bg"];
const TEXT = ["ink", "ink-muted", "ink-faint", "primary", "good", "warn", "crit"];
const ON_OWN = [
  ["on-primary", "primary"],
  ["primary", "primary-soft"],
  ["good", "good-soft"],
  ["warn", "warn-soft"],
  ["crit", "crit-soft"],
  ["ink-muted", "surface-muted"],
  ["nav-ink", "nav"],
  ["nav-ink-muted", "nav"],
  ["nav-ink", "nav-hover"],
  ["nav-ink-muted", "nav-hover"],
  ["nav-on-current", "nav-current"],
];
/** What marks out a control or the focus, which WCAG 1.4.11 holds to 3:1. */
const EDGES = [
  ["outline", "surface"],
  ["outline", "canvas"],
  ["nav-current", "nav"],
];

it("measures contrast", () => {
  expect(contrast("#000000", "#ffffff")).toBeCloseTo(21);
  expect(contrast("#777777", "#ffffff")).toBeCloseTo(4.48, 2);
});

it("gives each theme the same tokens", () => {
  expect(Object.keys(themes.dark).sort()).toEqual(Object.keys(themes.light).sort());
});

it("sets no colour outside the tokens", () => {
  const outside = css.replace(/(?<=\n)(:root|\.dark) \{[^{}]*\}/g, "");
  expect(outside.match(/#[0-9a-fA-F]{3,8}\b|\brgba?\(|\bhsla?\(/g)).toBeNull();
});

describe.each(Object.entries(themes))("in the %s theme", (_theme, colours) => {
  const pairs = [...TEXT.flatMap((text) => BACKGROUNDS.map((background) => [text, background])), ...ON_OWN];

  it.each(pairs)("%s is legible on %s", (text, background) => {
    expect(contrast(colours[text!]!, colours[background!]!)).toBeGreaterThanOrEqual(4.5);
  });

  it.each(EDGES)("%s stands out on %s", (edge, background) => {
    expect(contrast(colours[edge!]!, colours[background!]!)).toBeGreaterThanOrEqual(3);
  });

  it("does not draw a state that is on as a button or a link", () => {
    const gap = Math.abs(hue(colours.good!) - hue(colours.primary!));
    expect(Math.min(gap, 360 - gap)).toBeGreaterThanOrEqual(60);
  });
});
