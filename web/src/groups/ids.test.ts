import { expect, it } from "vitest";

import { headingIn, idsOf, matching, sheetOf, sorted } from "./ids.ts";

it("reads a text file one ID a line, each once", () => {
  const sheet = sheetOf("ids.txt", "text/plain", "﻿sensor-1\r\n  sensor-2 \n\nsensor-1\n");
  expect(sheet).toMatchObject({ columns: 1, heading: false });
  expect(idsOf("", sheet)).toMatchObject({ ids: ["sensor-1", "sensor-2"], refused: [] });
});

it("takes a one-column file's first row as a heading only where it reads like one", () => {
  for (const [name, text] of [
    ["ids.txt", "id\nsensor-1\n"],
    ["ids.csv", "serial\nA1\nA2\n"],
    ["ids.txt", "Device ID\n7\n8\n"],
  ] as const) {
    const sheet = sheetOf(name, "", text);
    expect(sheet.heading, text).toBe(true);
    expect(idsOf("", sheet).ids.length, text).toBe(text.split("\n").filter(Boolean).length - 1);
  }
  for (const text of ["sensor-0\nsensor-1\n", "A1\nA2\n", "pump\nvalve\n"]) {
    const sheet = sheetOf("ids.csv", "text/csv", text);
    expect(sheet.heading, text).toBe(false);
    expect(idsOf("", sheet).ids, text).toEqual(text.split("\n").filter(Boolean));
  }
  // The person can say otherwise either way.
  const sheet = sheetOf("ids.txt", "", "serial\nA1\n");
  expect(idsOf("", { ...sheet, heading: false }).ids).toEqual(["serial", "A1"]);
});

it("reads the picked column of a CSV, after its heading", () => {
  const text = 'site,device_id,note\noslo,sensor-1,"a, quoted ""note"""\nbergen,sensor-2,\n,,\n';
  const sheet = sheetOf("fleet.csv", "", text);
  expect(sheet).toMatchObject({ columns: 3, heading: true, column: 1, names: ["site", "device_id", "note"] });
  expect(idsOf("", sheet).ids).toEqual(["sensor-1", "sensor-2"]);
  expect(idsOf("", { ...sheet, column: 2 }).ids).toEqual(['a, quoted "note"']);
  expect(idsOf("", { ...sheet, heading: false }).ids).toEqual(["device_id", "sensor-1", "sensor-2"]);
});

it("keeps the first row of a table with no heading, and picks the column that holds IDs", () => {
  const sheet = sheetOf("fleet.csv", "", "oslo,sensor-1\nbergen,sensor-2\n");
  expect(sheet).toMatchObject({ columns: 2, heading: false, column: 1 });
  expect(idsOf("", sheet).ids).toEqual(["sensor-1", "sensor-2"]);
  expect(headingIn(sheet.rows, 0)).toBe(false);
});

it("finds the separator in every line, not only the first", () => {
  expect(sheetOf("a.csv", "", "A1\nA2,extra\n")).toMatchObject({ columns: 2, column: 0, heading: false });
  expect(sheetOf("a.tsv", "", "site\tid\noslo\tsensor-1\n")).toMatchObject({ columns: 2, column: 1, heading: true });
  expect(sheetOf("a.csv", "", "site;id\noslo;sensor-1\n")).toMatchObject({ columns: 2, column: 1 });
});

it("refuses an ID with a control character, and warns of one with a space, which it keeps", () => {
  const sheet = sheetOf("ids.txt", "", "sensor-1\nsensor 2\n");
  expect(idsOf("sensor-3\nsensor-1\nbad\u0007id", sheet)).toEqual({
    ids: ["sensor-3", "sensor-1", "sensor 2"],
    refused: ["bad\u0007id"],
    spaced: ["sensor 2"],
  });
});

it("says which IDs are new and which the group has", () => {
  expect(sorted(["a", "b", "c"], ["b", "z"])).toEqual({ fresh: ["a", "c"], members: ["b"] });
});

it("finds IDs as the server does, lowering only A to Z", () => {
  const ids = ["Sensor-1", "Äpfel-1", "äpfel-2", "pump"];
  expect(matching(ids, undefined)).toEqual(ids);
  expect(matching(ids, "SENSOR")).toEqual(["Sensor-1"]);
  expect(matching(ids, "ä")).toEqual(["äpfel-2"]);
  expect(matching(ids, "Ä")).toEqual(["Äpfel-1"]);
});
