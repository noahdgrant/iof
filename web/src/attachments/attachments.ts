/** What plugins attach to flags and flag templates (design/plugins.md, "Attachments"): the
 * attachments the plugins granted the project declare, and which of them a form offers. No
 * plugin is named here: each comes from what the server lists. */
import { useQuery } from "@tanstack/react-query";

import { answered, operator } from "../api/client.ts";
import type { components } from "../api/schema";
import type { Schema } from "../plugin-actions/schema.ts";

export type Declared = Omit<components["schemas"]["DeclaredAttachment"], "schema"> & { schema: Schema };
export type Attachment = components["schemas"]["Attachment"];

/** An attachment as a flag or a template has it: its title and whether its plugin is on are
 * there where the server shows them. */
export type Given = Attachment & { title?: string | null; plugin_on?: boolean };

/** The attachments the plugins granted the project declare. Any level may read them. */
export const useDeclaredAttachments = (project: string | undefined, { enabled = true }: { enabled?: boolean } = {}) =>
  useQuery({
    queryKey: ["plugin-attachments", project],
    enabled,
    refetchInterval: false,
    queryFn: async () => (await answered(operator(project).GET("/v1/plugin-attachments"))).attachments as Declared[],
  });

/** One attachment a form or a page offers, with the value given, if any. `schema` is missing
 * where no plugin declares it now, and then it can only be kept or removed. */
export interface Offered {
  plugin: string;
  name: string;
  title: string;
  schema: Schema | undefined;
  on: boolean;
  value: unknown;
}

const same = (one: { plugin: string; name: string }, other: { plugin: string; name: string }) => one.plugin === other.plugin && one.name === other.name;

/** Each attachment a plugin on declares, and each one given already, in the order the server
 * lists the declared ones and then the rest. One whose plugin is off is offered only where it
 * is given, to keep or remove. */
export function offeredOf(declared: Declared[], given: Given[]): Offered[] {
  const listed = declared.flatMap((each): Offered[] => {
    const had = given.find((one) => same(one, each));
    if (!each.plugin_on && !had) return [];
    return [{ plugin: each.plugin, name: each.name, title: each.title, schema: each.schema, on: each.plugin_on, value: had?.value }];
  });
  const rest = given
    .filter((one) => !declared.some((each) => same(one, each)))
    .map((one): Offered => ({
      plugin: one.plugin,
      name: one.name,
      title: one.title ?? `${one.name} of ${one.plugin}`,
      schema: undefined,
      on: false,
      value: one.value,
    }));
  return [...listed, ...rest];
}
