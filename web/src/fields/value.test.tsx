import { renderToStaticMarkup } from "react-dom/server";
import { expect, it } from "vitest";

import { FieldValue } from "./value.tsx";

const shown = (value: string, choices: string[] | undefined) => renderToStaticMarkup(<FieldValue value={value} choices={choices} onChange={() => {}} />);

it("offers a field's choices in a select, and a box of text for one with none", () => {
  const select = shown("vip", ["standard", "vip"]);
  expect(select).toMatch(/^<select/);
  expect([...select.matchAll(/<option value="([^"]*)"/g)].map(([, value]) => value)).toEqual(["", "standard", "vip"]);
  expect(select).toContain('<option value="vip" selected="">vip</option>');

  expect(shown("oslo", undefined)).toMatch(/^<input[^>]* value="oslo"/);
  expect(shown("oslo", undefined)).not.toContain("<select");
});

it("keeps offering a value the choices read lack", () => {
  const select = shown("gold", ["standard", "vip"]);
  expect([...select.matchAll(/<option value="([^"]*)"/g)].map(([, value]) => value)).toEqual(["", "gold", "standard", "vip"]);
});
