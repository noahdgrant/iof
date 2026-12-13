import { expect, it } from "vitest";

import { refusal } from "./client.ts";

it("says what the API said", () => {
  const error = refusal(403, { error: "needs the permission flags.create" });
  expect([error.status, error.message, error.signIn]).toEqual([403, "needs the permission flags.create", true]);
});

it("knows a server with sign-in off", () => {
  expect(refusal(401, { error: "the session has ended; sign in again", sign_in: false }).signIn).toBe(false);
});

it("has a message for an answer that says none", () => {
  expect(refusal(502, null).message).toBe("the server refused the request");
});
