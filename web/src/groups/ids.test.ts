import { expect, it } from "vitest";

import { idsOf, sheetOf, sorted } from "./ids.ts";

it("reads a text file one ID a line, each once", () => {
  const sheet = sheetOf("ids.txt", "text/plain", "\uFEFFsensor-1\r\n  sensor-2 \n\nsensor-1\n");
  expect(sheet).toMatchObject({ columns: 1, heading: false });
  expect(idsOf("", sheet)).toEqual({ ids: ["sensor-1", "sensor-2"], refused: [] });
});

it("reads the picked column of a CSV, after its heading", () => {
  const text = 'site,device_id,note\noslo,sensor-1,"a, quoted ""note"""\nbergen,sensor-2,\n,,\n';
  const sheet = sheetOf("fleet.csv", "", text);
  expect(sheet).toMatchObject({ columns: 3, heading: true, column: 1, names: ["site", "device_id", "note"] });
  expect(idsOf("", sheet)).toEqual({ ids: ["sensor-1", "sensor-2"], refused: [] });
  expect(idsOf("", { ...sheet, column: 2 }).refused).toEqual(['a, quoted "note"']);
  expect(idsOf("", { ...sheet, heading: false }).ids).toEqual(["device_id", "sensor-1", "sensor-2"]);
});

it("takes a one-column CSV's first row as a heading only when it reads like one", () => {
  expect(sheetOf("a.csv", "text/csv", "id\nsensor-1\n")).toMatchObject({ heading: true, column: 0 });
  expect(sheetOf("a.csv", "text/csv", "sensor-0\nsensor-1\n")).toMatchObject({ heading: false });
  expect(sheetOf("a.tsv", "", "site\tid\noslo\tsensor-1\n")).toMatchObject({ columns: 2, column: 1 });
  expect(sheetOf("a.csv", "", "site;id\noslo;sensor-1\n")).toMatchObject({ columns: 2, column: 1 });
});

it("refuses an ID with a space or a control character in it, and joins typed IDs to the file's", () => {
  const sheet = sheetOf("ids.txt", "", "sensor-1\nsensor 2\n");
  expect(idsOf("sensor-3\nsensor-1\nbad\u0007id", sheet)).toEqual({ ids: ["sensor-3", "sensor-1"], refused: ["bad\u0007id", "sensor 2"] });
});

it("says which IDs are new and which the group has", () => {
  expect(sorted(["a", "b", "c"], ["b", "z"])).toEqual({ fresh: ["a", "c"], members: ["b"] });
});
