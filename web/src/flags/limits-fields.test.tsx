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

it("names a revision given twice, as the description of the rows that give it", () => {
  const html = render(["rev-b", "rev-c", "rev-b"]);
  const reason = /<p id="([^"]+)"[^>]*>rev-b is given twice\.<\/p>/.exec(html)?.[1];
  expect(reason).toBeDefined();
  expect(html.split(`aria-describedby="${reason}"`)).toHaveLength(3);
  expect(html).toContain('aria-invalid="true"');
});

it("gives a form its hardware as rows, and says limits are rarely needed", () => {
  const html = renderToStaticMarkup(<LimitsFields legend="Limits" drafts={[]} hardware={["rev-b"]} onDrafts={() => {}} onHardware={() => {}} />);
  expect(html).toContain('aria-label="Hardware revision 1"');
  expect(html).toContain('value="rev-b"');
  expect(html).toContain("Add hardware revision");
  expect(html).toContain("Hardware revisions it works on (none: any hardware)");
  expect(html).toContain("Firmware limits are rarely needed: a device gets a flag only when its firmware declares it.");
});

it("tells the narrowing dialog that no hardware leaves each flag's own, with no firmware note", () => {
  const html = renderToStaticMarkup(
    <LimitsFields legend="Limits" narrowing drafts={[]} hardware={[]} onDrafts={() => {}} onHardware={() => {}} />,
  );
  expect(html).toContain("Hardware revisions to narrow them to (none: each keeps its own)");
  expect(html).not.toContain("any hardware");
  expect(html).not.toContain("rarely needed");
});
