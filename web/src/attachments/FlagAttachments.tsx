/** What the plugins on in the project attach to a flag, each a section under the title its
 * plugin declares, and attaching, editing and detaching one (design/plugins.md,
 * "Attachments"). Nothing shows where no plugin declares one and the flag has none, nor, on an
 * active flag, for a plugin on with pages of its own, whose own section shows it. */
import { useMemo, useState } from "react";

import { operator, type Session } from "../api/client.ts";
import { ChangeButton } from "../components/change-button.tsx";
import { ChangeDialog } from "../components/dialog.tsx";
import { SectionHeading } from "../components/page-heading.tsx";
import { Badge } from "../components/ui/badge.tsx";
import type { Flag } from "../flags/describe.ts";
import { Fields } from "../plugin-actions/fields.tsx";
import { Shown } from "../plugin-actions/result.tsx";
import { attachedOf, attachmentOf, viewOf, type Draft } from "../plugin-actions/schema.ts";
import { WITH_PAGES_OF_ITS_OWN } from "../plugin-actions/own-pages.ts";
import { offeredOf, useDeclaredAttachments, type Offered } from "./attachments.ts";

/** `changes` is whether the person may change the flag's attachments, as its fields. */
export function FlagAttachments({ flag, project, session, changes }: { flag: Flag; project: string | undefined; session: Session; changes: boolean }) {
  const declared = useDeclaredAttachments(project, { enabled: session.level !== null });
  const [asked, setAsked] = useState<{ offered: Offered; change: "edit" | "detach" }>();
  if (declared.isError) return <p role="alert">{declared.error.message}</p>;
  // A plugin with pages of its own shows what it keeps with an active flag in its own section,
  // such as rollout schedules' in Schedules, while it is on.
  const own = (each: Offered) => each.on && flag.state === "active" && each.plugin in WITH_PAGES_OF_ITS_OWN;
  const offered = offeredOf(declared.data ?? [], flag.attachments ?? []).filter((each) => !own(each));
  if (offered.length === 0) return null;
  const context = { project, csrf: session.csrf, onClose: () => setAsked(undefined) };
  return (
    <>
      {offered.map((each) => {
        const set = each.value !== undefined;
        return (
          <section key={`${each.plugin} ${each.name}`} aria-label={each.title} className="flex flex-col gap-3">
            <div className="flex min-h-8 items-end gap-2.5">
              <div className="mr-auto">
                <div className="flex items-center gap-2">
                  <SectionHeading>{each.title}</SectionHeading>
                  {!each.on && <Badge>Plugin off</Badge>}
                </div>
                <p className="text-xs text-ink-muted">
                  {each.on
                    ? `What the plugin ${each.plugin} keeps with the flag, and checks when it is set.`
                    : `The plugin ${each.plugin} is off, so it keeps this as it is and checks nothing.`}
                </p>
              </div>
              {changes && each.on && each.schema && (
                <ChangeButton
                  offer={`${set ? "Edit" : "Attach"} ${each.title}`}
                  aria-label={`${set ? "Edit" : "Attach"} ${each.title}`}
                  onClick={() => setAsked({ offered: each, change: "edit" })}
                >
                  {set ? "Edit" : "Attach"}
                </ChangeButton>
              )}
              {changes && set && (
                <ChangeButton offer={`Detach ${each.title}`} aria-label={`Detach ${each.title}`} onClick={() => setAsked({ offered: each, change: "detach" })}>
                  Detach
                </ChangeButton>
              )}
            </div>
            <div className="rounded-lg border border-line bg-surface px-4 py-2.5">
              {set ? <Shown view={viewOf(each.schema ?? {}, each.value)} label={each.title} /> : <p>Not attached.</p>}
            </div>
          </section>
        );
      })}
      {asked?.change === "edit" && <AttachDialog {...context} flag={flag.name} offered={asked.offered} session={session} />}
      {asked?.change === "detach" && (
        <ChangeDialog
          title={`Detach ${asked.offered.title} from ${flag.name}`}
          {...context}
          label="Detach"
          danger
          change={() =>
            operator(project).DELETE("/v1/flags/{name}/attachments/{plugin}/{attachment}", {
              params: { path: { name: flag.name, plugin: asked.offered.plugin, attachment: asked.offered.name } },
              headers: { "X-IoF-CSRF": session.csrf },
            })
          }
        >
          <p>The flag no longer has it, and what the plugin {asked.offered.plugin} does with it stops.</p>
        </ChangeDialog>
      )}
    </>
  );
}

function AttachDialog(props: { flag: string; offered: Offered; session: Session; project: string | undefined; csrf: string; onClose: () => void }) {
  const { flag, offered, session, project, csrf, onClose } = props;
  const named = useMemo(() => attachmentOf("value", offered.title, offered.schema ?? {}, offered.value), [offered]);
  const [draft, setDraft] = useState<Record<string, Draft>>({ value: named.initial });
  const taken = attachedOf(named, draft.value);
  const empty = taken.value === undefined && taken.wrong.length === 0;
  return (
    <ChangeDialog
      title={`${offered.value === undefined ? "Attach" : "Edit"} ${offered.title} of ${flag}`}
      project={project}
      onClose={onClose}
      className="w-[min(560px,94%)]"
      label="Save"
      ready={taken.value !== undefined && taken.wrong.length === 0}
      refused={taken.wrong.join(" ") || (empty ? `Give ${offered.title} a value, or detach it.` : undefined)}
      change={() =>
        operator(project).PUT("/v1/flags/{name}/attachments/{plugin}/{attachment}", {
          params: { path: { name: flag, plugin: offered.plugin, attachment: offered.name } },
          headers: { "X-IoF-CSRF": csrf },
          body: taken.value,
        })
      }
    >
      <p className="mb-3 text-ink-muted">The plugin {offered.plugin} checks it when it is saved, and may refuse it.</p>
      <Fields
        fields={[named]}
        draft={draft}
        onChange={(changed) => setDraft(changed as Record<string, Draft>)}
        where={{ project, session, plugin: offered.plugin }}
      />
    </ChangeDialog>
  );
}
