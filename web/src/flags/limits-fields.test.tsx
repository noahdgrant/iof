import { renderToStaticMarkup } from "react-dom/server";
import { expect, it } from "vitest";

import { HardwareRows, LimitsFields } from "./limits-fields.tsx";

const render = (rows: string[]) => renderToStaticMarkup(<HardwareRows rows={rows} onRows={() => {}} />);

it("shows a box and a remove button for each hardware revision, and Add below", () => {
  const html = render(["rev-b", "rev-c"]);
  expect(html).toContain('aria-label="Hardware revision 1"');
  expect(html).toContain('value="rev-c"');
  expect(html).toContain('aria-label="Remove hardware revision 2"');
  expect(html).toContain("Add hardware revision");
  expect(html).not.toContain("any hardware");
});

it("says the flag runs on any hardware while there are no rows", () => {
  const html = render([]);
  expect(html).not.toContain("Hardware revision 1");
  expect(html).toContain("Add hardware revision");
  expect(html).toContain("With no hardware revisions, it works on any hardware.");
});

it("names a revision given twice, as the description of the rows that give it", () => {
  const html = render(["rev-b", "rev-c", "rev-b"]);
  const reason = /<p id="([^"]+)"[^>]*>rev-b is given twice\.<\/p>/.exec(html)?.[1];
  expect(reason).toBeDefined();
  expect(html.split(`aria-describedby="${reason}"`)).toHaveLength(3);
  expect(html).toContain('aria-invalid="true"');
});

it("leaves the any-hardware line to a form that says so itself", () => {
  expect(renderToStaticMarkup(<HardwareRows rows={[]} onRows={() => {}} quiet />)).not.toContain("any hardware");
});

it("gives the new-flag form and the narrowing dialog their hardware as rows", () => {
  const html = renderToStaticMarkup(<LimitsFields legend="Limits" drafts={[]} hardware={["rev-b"]} onDrafts={() => {}} onHardware={() => {}} />);
  expect(html).toContain('aria-label="Hardware revision 1"');
  expect(html).toContain('value="rev-b"');
  expect(html).toContain("Add hardware revision");
});
