/** The first part of a path that is the server's and no page of the application. The server
 * holds the same list. */
const SERVER_PATHS = ["api", "connector", "health", "mcp", "v1"];

/** `path` if it is a page of the application, which sign-in may return to, and nothing
 * otherwise. The server checks the same. */
export function returnable(path: string | undefined): string | undefined {
  if (path === undefined || !path.startsWith("/") || path.startsWith("//") || path.includes("\\")) return undefined;
  const first = path.slice(1).split(/[/?#]/)[0]!;
  return SERVER_PATHS.includes(first) ? undefined : path;
}

/** The sign-in page that comes back to `from`. */
export function signInPage(from: string): string {
  return `/sign-in?${new URLSearchParams({ back: from })}`;
}
