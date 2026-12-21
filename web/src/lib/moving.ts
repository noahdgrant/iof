/** Moving about a page by the keyboard. What has the focus is where the person is, so a row
 * they move to is read out and Enter opens it, with nothing else to keep in step. Each
 * answers whether there was anywhere to go. */
import type { RouterHistory } from "@tanstack/react-router";

/** On the search box of a list (components/list.tsx). */
export const SEARCHES = { "data-list-search": "" };
/** On the link from the page of one thing to its list (components/page-heading.tsx). */
export const LEADS_BACK = { "data-leads-back": "" };
/** On the control that opens a row, where that is not the row's first. */
export const OPENS_ROW = { "data-opens-row": "" };
/** On what is shown under a row, which belongs to that row and is none itself. */
export const BELOW_ROW = { "data-below-row": "" };

const all = <Found extends HTMLElement>(selector: string) => [...document.querySelectorAll<Found>(`main ${selector}`)];

/** Goes to the search box: on a page of several lists, that of the list the focus is in. */
export function toSearch(): boolean {
  const boxes = all<HTMLInputElement>("[data-list-search]");
  const here = document.activeElement;
  const above = boxes.filter((box) => here?.closest("main table") && box.compareDocumentPosition(here) & Node.DOCUMENT_POSITION_FOLLOWING);
  const box = above.at(-1) ?? boxes[0];
  box?.focus();
  box?.select();
  return box !== undefined;
}

/** Leaves the search box, where the focus is in it, keeping what it searches for. */
export function leaveSearch(): boolean {
  const box = document.activeElement;
  if (!(box instanceof HTMLElement && box.matches("[data-list-search]"))) return false;
  box.blur();
  return true;
}

/** The page last left by going back, whose row is where the person was. It is known only on
 * the page that led to, and until the person moves there. */
let left: { path: string; forget: () => void } | undefined;

/** Moves to the next row, or with -1 the one before: to the control that opens it, or else
 * its first, which is the link to what it lists where there is one. */
export function toRow(step: 1 | -1): boolean {
  const rows = all("tbody > tr:not([data-below-row])");
  const focused = document.activeElement;
  const here = rows.findIndex(
    (row) => row.contains(focused) || (row.nextElementSibling?.matches("[data-below-row]") && row.nextElementSibling.contains(focused)),
  );
  const was = left ? rows.findIndex((row) => row.querySelector("a")?.pathname === left?.path) : -1;
  if (rows.length > 0) left?.forget();
  const at = here >= 0 ? here + step : was >= 0 ? was : step === 1 ? 0 : rows.length - 1;
  const row = rows[at];
  if (!row) return rows.length > 0;
  const control = row.querySelector<HTMLElement>("[data-opens-row]") ?? row.querySelector<HTMLElement>("a[href], button:enabled, summary");
  if (!control) row.tabIndex = -1;
  (control ?? row).focus();
  return true;
}

/** Goes back from the page of one thing: to the page before, or to its list where the person
 * came from outside the application. */
export function goBack(history: Pick<RouterHistory, "canGoBack" | "back" | "subscribe">): boolean {
  const list = document.querySelector<HTMLElement>("[data-leads-back]");
  if (!list) return false;
  left?.forget();
  let arrived = false;
  const stop = history.subscribe(() => {
    if (arrived) left?.forget();
    arrived = true;
  });
  left = {
    path: window.location.pathname,
    forget: () => {
      stop();
      left = undefined;
    },
  };
  if (history.canGoBack()) history.back();
  else list.click();
  return true;
}
