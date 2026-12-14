import { expect, it } from "vitest";

import { fingerprint } from "./files.ts";

it("finds a key's fingerprint as the server does", async () => {
  expect(await fingerprint(" RWQBAgMEBQYHCAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8g\n")).toBe(
    "ae216c2ef5247a3782c135efa279a3e4cdc61094270f5d2be58c6204b7a612c9",
  );
});

it("finds none in what is not a minisign public key", async () => {
  for (const typed of ["", "untrusted comment: minisign public key", "AAAA", btoa("X".repeat(42))]) {
    expect(await fingerprint(typed)).toBeUndefined();
  }
});
