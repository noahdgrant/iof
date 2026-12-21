/** The attachments a flag template gives each flag made from it, as part of the template's
 * form: one for each attachment a plugin on declares, under its title. Saving replaces the
 * template whole, so one whose plugin is off is kept as it is, or removed. */
import { X } from "lucide-react";

import type { Session } from "../api/client.ts";
import { Badge } from "../components/ui/badge.tsx";
import { Fields } from "../plugin-actions/fields.tsx";
import { Shown } from "../plugin-actions/result.tsx";
import { attachedOf, attachmentOf, viewOf, type Draft, type Named } from "../plugin-actions/schema.ts";
import type { Attachment, Offered } from "./attachments.ts";

/** One offered attachment as the form holds it: a field where its plugin is on, or the value
 * kept, or nothing once removed. */
export interface Held {
  offered: Offered;
  named: Named | undefined;
  draft: Draft;
  kept: boolean;
}

export const heldOf = (offered: Offered): Held => {
  const named = offered.on && offered.schema ? attachmentOf("value", offered.title, offered.schema, offered.value) : undefined;
  return { offered, named, draft: named?.initial ?? "", kept: offered.value !== undefined };
};

/** What the form gives the template, and what is wrong with what is typed. */
export function attachmentsOf(held: Held[]): { attachments: Attachment[]; wrong: string[] } {
  const attachments: Attachment[] = [];
  const wrong: string[] = [];
  for (const { offered, named, draft, kept } of held) {
    const { plugin, name } = offered;
    if (!named) {
      if (kept) attachments.push({ plugin, name, value: offered.value });
      continue;
    }
    const taken = attachedOf(named, draft);
    wrong.push(...taken.wrong);
    if (taken.value !== undefined) attachments.push({ plugin, name, value: taken.value });
  }
  return { attachments, wrong };
}

export function TemplateAttachments({
  held,
  onChange,
  project,
  session,
}: {
  held: Held[];
  onChange: (held: Held[]) => void;
  project: string | undefined;
  session: Session;
}) {
  const change = (at: number, changed: Partial<Held>) => onChange(held.map((each, index) => (index === at ? { ...each, ...changed } : each)));
  return (
    <>
      {held.map((each, at) => {
        const { offered, named, draft, kept } = each;
        const key = `${offered.plugin} ${offered.name}`;
        if (named) {
          return (
            <div key={key}>
              <Fields
                fields={[named]}
                draft={{ value: draft }}
                onChange={(changed) => change(at, { draft: (changed as Record<string, Draft>).value ?? "" })}
                where={{ project, session, plugin: offered.plugin }}
              />
            </div>
          );
        }
        if (!kept) return null;
        return (
          <fieldset key={key} className="mb-3 min-w-0 rounded-md border border-line px-3 py-2">
            <legend className="px-1 text-xs text-ink-muted">{offered.title}</legend>
            <div className="flex items-start gap-2">
              <div className="mr-auto min-w-0">
                <Badge>Plugin off</Badge>
                <p className="mb-1 text-xs text-ink-muted">The plugin {offered.plugin} is off, so it is kept as it is.</p>
                <Shown view={viewOf(offered.schema ?? {}, offered.value)} label={offered.title} />
              </div>
              <button
                type="button"
                aria-label={`Remove ${offered.title}`}
                title="Remove"
                className="grid size-8 shrink-0 cursor-pointer place-items-center rounded-md text-ink-muted hover:bg-surface-muted hover:text-crit"
                onClick={() => change(at, { kept: false })}
              >
                <X aria-hidden="true" className="size-4" />
              </button>
            </div>
          </fieldset>
        );
      })}
    </>
  );
}
