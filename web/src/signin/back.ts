/** Where the application is served. */
export const BASE = "/ui/next";

/** `path` if it is a page of the application, which sign-in may return to, and nothing
 * otherwise. The server checks the same. */
export function returnable(path: string | undefined): string | undefined {
  if (path === undefined || !path.startsWith(BASE)) return undefined;
  const rest = path.slice(BASE.length);
  return rest === "" || rest.startsWith("/") || rest.startsWith("?") ? path : undefined;
}

/** The sign-in page that comes back to `from`. */
export function signInPage(from: string): string {
  return `${BASE}/sign-in?${new URLSearchParams({ back: from })}`;
}
