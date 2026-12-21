import { renderToStaticMarkup } from "react-dom/server";
import { expect, it } from "vitest";

import { TemplateFields } from "./dialogs.tsx";

it("offers a flag field's choices in a select, and a box of text for one with none", () => {
  const shown = renderToStaticMarkup(
    <TemplateFields
      project="default"
      names={["state", "ticket"]}
      values={{ state: "open", ticket: "UI-12" }}
      choices={{ state: ["open", "done"] }}
      onChange={() => {}}
    />,
  );
  const [state, ticket] = shown.split("</label>");
  expect(state).toContain("<select");
  expect([...state!.matchAll(/<option value="([^"]*)"/g)].map(([, value]) => value)).toEqual(["", "open", "done"]);
  expect(state).toContain('<option value="open" selected="">open</option>');
  expect(ticket).not.toContain("<select");
  expect(ticket).toMatch(/<input[^>]* value="UI-12"/);
});
