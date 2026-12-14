/** The keyboard shortcuts (design/ui.md, "The keyboard"): the one list of them, which the keys
 * are read by and the dialog of them shows. */

/** What a key asks the shell for. `Enter` is the browser's own: the row moved to has the
 * focus, so it opens what is focused. */
export type Action = "palette" | "shortcuts" | "search" | "next" | "previous" | "back";

export const isMac = () => /mac|iphone|ipad/i.test(navigator.platform);

export const SHORTCUTS: { key: string; does: string; action?: Action }[] = [
  { key: "/", does: "Search the list", action: "search" },
  { key: "J", does: "Go to the next row", action: "next" },
  { key: "K", does: "Go to the row before", action: "previous" },
  { key: "Enter", does: "Open the row" },
  { key: "Escape", does: "Go back, or leave the search", action: "back" },
  { key: "?", does: "Show the shortcuts", action: "shortcuts" },
];

interface Press {
  key: string;
  ctrlKey: boolean;
  metaKey: boolean;
  altKey: boolean;
}

interface Where {
  mac: boolean;
  /** Whether the person types in a field, has a menu open or a dialog. */
  busy: boolean;
  /** Whether they have the single keys on. */
  single: boolean;
}

/** What a press of a key asks for, or nothing. */
export function actionOf({ key, ctrlKey, metaKey, altKey }: Press, { mac, busy, single }: Where): Action | undefined {
  if (altKey) return undefined;
  const pressed = key.length === 1 ? key.toUpperCase() : key;
  if (pressed === "K" && (mac ? metaKey && !ctrlKey : ctrlKey && !metaKey)) return "palette";
  if (ctrlKey || metaKey || busy || !single) return undefined;
  return SHORTCUTS.find((shortcut) => shortcut.key === pressed)?.action;
}

const KEY = "iof-single-keys";

/** Whether the single keys do anything, which the person chooses in this browser: someone who
 * speaks to their computer can set them off without meaning to (WCAG 2.1.4). */
export const singleKeys = () => localStorage.getItem(KEY) !== "off";

export function setSingleKeys(on: boolean) {
  if (on) localStorage.removeItem(KEY);
  else localStorage.setItem(KEY, "off");
}
