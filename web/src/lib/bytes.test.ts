import { expect, it } from "vitest";

import { bytes, bytesIn, wholeIn } from "./bytes.ts";

it("writes a size in the largest unit that holds it whole, so that it can be typed back", () => {
  for (const [size, words] of [
    [0, "0 bytes"],
    [1, "1 byte"],
    [1000, "1,000 bytes"],
    [65536, "64 KiB"],
    [67108864, "64 MiB"],
    [67108865, "67,108,865 bytes"],
    [2147483648, "2 GiB"],
  ] as const) {
    expect(bytes(size)).toBe(words);
    if (size > 0) expect(bytesIn(words)).toBe(size);
  }
});

it("rounds a measured size", () => {
  expect(bytes(1_245_184, true)).toBe("1.2 MiB");
  expect(bytes(64 << 20, true)).toBe("64 MiB");
  expect(bytes(512, true)).toBe("512 bytes");
});

it("reads a size with or without its unit", () => {
  expect(bytesIn("65536")).toBe(65536);
  expect(bytesIn(" 1.5mib ")).toBe(1_572_864);
  expect(bytesIn("64 mb")).toBeUndefined();
  expect(bytesIn("0")).toBeUndefined();
  expect(bytesIn("lots")).toBeUndefined();
});

it("reads a whole number above 0", () => {
  expect(wholeIn("2,000")).toBe(2000);
  expect(wholeIn(" 500 ")).toBe(500);
  for (const typed of ["", "0", "-1", "1.5", "2s"]) expect(wholeIn(typed)).toBeUndefined();
});
