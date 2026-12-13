/** Light or dark: the browser's preference until the person chooses, and the choice is kept
 * in the browser (design/ui.md, "The look"). */
export const THEMES = ["auto", "light", "dark"] as const;
export type Theme = (typeof THEMES)[number];

const KEY = "iof-theme";

export function named(text: string | null): Theme {
  return THEMES.find((theme) => theme === text) ?? "auto";
}

export function isDark(theme: Theme, browserPrefersDark: boolean): boolean {
  return theme === "auto" ? browserPrefersDark : theme === "dark";
}

const preference = () => window.matchMedia("(prefers-color-scheme: dark)");

export function chosen(): Theme {
  return named(localStorage.getItem(KEY));
}

function show() {
  document.documentElement.classList.toggle("dark", isDark(chosen(), preference().matches));
}

export function choose(theme: Theme) {
  localStorage.setItem(KEY, theme);
  show();
}

/** Puts the theme on the page, and follows the browser's preference and other tabs. */
export function startTheme() {
  show();
  preference().addEventListener("change", show);
  window.addEventListener("storage", show);
}
