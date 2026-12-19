import { mkdirSync, mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { afterEach, beforeEach, describe, expect, it } from "vitest";

import { notice, packageDirectory } from "./licences.ts";

let root: string;
beforeEach(() => {
  root = mkdtempSync(join(tmpdir(), "iof-licences-"));
});
afterEach(() => rmSync(root, { recursive: true }));

function fakePackage(license: string | undefined, files: Record<string, string> = {}, name = "pkg"): string {
  const directory = join(root, "pkg");
  mkdirSync(directory);
  writeFileSync(join(directory, "package.json"), JSON.stringify({ name, version: "1.2.3", license }));
  for (const [name, text] of Object.entries(files)) writeFileSync(join(directory, name), text);
  return directory;
}

describe("the notice of a bundled package", () => {
  it("holds the package's own licence text", () => {
    const directory = fakePackage("ISC", { LICENSE: "The ISC text\n" });
    expect(notice(directory)).toBe("pkg 1.2.3 (ISC)\n\nThe ISC text\n");
  });

  it("holds the MIT text for a package that ships none", () => {
    expect(notice(fakePackage("MIT"))).toContain("Permission is hereby granted, free of charge");
  });

  it("holds the notices of the code a package bundles from others", () => {
    const directory = fakePackage("MIT", { LICENSE: "The MIT text", THIRD_PARTY_NOTICES: "d3 is used under the ISC License" });
    expect(notice(directory)).toBe("pkg 1.2.3 (MIT)\n\nThe MIT text\n\nd3 is used under the ISC License\n");
  });

  it("refuses a licence that is not allowed", () => {
    expect(() => notice(fakePackage("GPL-3.0"))).toThrow('pkg 1.2.3 is licensed "GPL-3.0"');
  });

  it("allows the font licence for a font package only", () => {
    const files = { LICENSE: "The OFL text\n" };
    expect(notice(fakePackage("OFL-1.1", files, "@fontsource/x"))).toContain("The OFL text");
    rmSync(join(root, "pkg"), { recursive: true });
    expect(() => notice(fakePackage("OFL-1.1", files))).toThrow("not allowed");
  });

  it("refuses a package that names no licence", () => {
    expect(() => notice(fakePackage(undefined))).toThrow("not at all");
  });

  it("refuses a licence with no text to ship", () => {
    expect(() => notice(fakePackage("Apache-2.0"))).toThrow("ships no licence file");
  });
});

describe("the package a module is from", () => {
  it("is the innermost one, scoped or not", () => {
    expect(packageDirectory("/w/node_modules/a/node_modules/@s/b/dist/x.js")).toBe("/w/node_modules/a/node_modules/@s/b");
    expect(packageDirectory("/w/node_modules/react/index.js")).toBe("/w/node_modules/react");
  });

  it("is none for the application's own", () => {
    expect(packageDirectory("/w/src/main.tsx")).toBeUndefined();
  });
});
