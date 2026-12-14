/** Why a sign-in did not finish, by the code the server sends the browser back with
 * (`Failure` in `server/iof-server/src/ui/sign_in.rs`). */
const FAILURES = new Map([
  ["unreachable", "The server could not reach the identity provider. Its log says why."],
  ["refused", "The identity provider refused the sign-in."],
  ["incomplete", "The identity provider sent you back without an answer."],
  ["not-begun-here", "That sign-in was not begun in this browser."],
  ["expired", "That sign-in has expired or was already used."],
  ["unchecked", "The identity provider's answer could not be checked. The server's log says why."],
  ["server", "The server could not complete the sign-in. Its log says why."],
]);

/** The words for `code`. A link can hold any other, which is not shown. */
export function failure(code: string | undefined): string | undefined {
  return code === undefined ? undefined : (FAILURES.get(code) ?? "The sign-in did not finish.");
}
