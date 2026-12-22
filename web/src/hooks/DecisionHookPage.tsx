/** One decision hook: the service it asks, how long a change waits, and what its silence
 * does, with the changes to it as buttons. */
import { useParams } from "@tanstack/react-router";
import { useState } from "react";

import { Ago } from "../components/ago.tsx";
import { ChangeButton } from "../components/change-button.tsx";
import { Fact, Facts } from "../components/facts.tsx";
import { Breadcrumb, PageHeading, SectionHeading } from "../components/page-heading.tsx";
import { count } from "../lib/count.ts";
import { admin, useSession } from "../lib/person.ts";
import { useProject } from "../lib/project.ts";
import { ASKED, NEVER_ASKED } from "../standards/describe.ts";
import { RemoveDecisionHook, RULES, SetDecisionHook, type DecisionHook } from "./dialogs.tsx";
import { useDecisionHooks } from "./reads.ts";

/** The host and path of a service's URL, which tell two hooks on one host apart. Its query
 * is left out: it may carry a token, which the browser would keep in its history. */
const placeOf = (url: string) => {
  try {
    const { host, pathname } = new URL(url);
    return pathname === "/" ? host : `${host}${pathname}`;
  } catch {
    return url;
  }
};

export function DecisionHookPage() {
  const project = useProject();
  const { id = "" } = useParams({ strict: false });
  const { data: session } = useSession(project);
  const manages = admin(session);
  const { data, error } = useDecisionHooks(project, manages);
  const [asked, setAsked] = useState<{ kind: "edit" | "delete"; hook: DecisionHook }>();
  const hook = data?.hooks.find((each) => String(each.id) === id);

  const crumbs = <Breadcrumb to="/decision-hooks" list="Decision hooks" name={hook ? placeOf(hook.url) : id} project={project} />;
  if (!session || !hook) {
    const failed = error?.message ?? (data ? `This project has no decision hook ${id}.` : undefined);
    return (
      <>
        {crumbs}
        <PageHeading title={`Decision hook ${id}`} />
        {failed ? <p role="alert">{failed}</p> : <p>{session && !manages ? "Only the project's admins can see decision hooks." : "Loading…"}</p>}
      </>
    );
  }
  const context = { project, csrf: session.csrf, onClose: () => setAsked(undefined) };
  return (
    <>
      {crumbs}
      <header className="-mt-1 flex flex-wrap items-center gap-2.5">
        <PageHeading title={placeOf(hook.url)} />
        <span className="mr-auto" />
        <ChangeButton offer="Edit decision hook" onClick={() => setAsked({ kind: "edit", hook })}>
          Edit
        </ChangeButton>
        <ChangeButton offer="Delete decision hook" variant="warning" onClick={() => setAsked({ kind: "delete", hook })}>
          Delete
        </ChangeButton>
      </header>
      {/* What was last read stays, and so does a change under way, when reading it again fails. */}
      {error && <p role="alert">{error.message}</p>}
      <Facts label="Decision hook">
        <Fact name="URL" className="col-span-full">
          <span className="font-mono text-xs break-all">{hook.url}</span>
        </Fact>
        <Fact name="Timeout">{count(hook.timeout_ms)} ms</Fact>
        <Fact name="With no answer">{RULES[hook.on_no_answer]}</Fact>
        <Fact name="Registered">
          <Ago at={hook.created_at} className="text-[length:inherit] text-ink" />
        </Fact>
      </Facts>
      <SectionHeading>Asked about</SectionHeading>
      <ul className="list-disc pl-5">
        {ASKED.map((each) => (
          <li key={each}>{each}</li>
        ))}
      </ul>
      <SectionHeading>Never asked about</SectionHeading>
      <ul className="list-disc pl-5">
        {NEVER_ASKED.map((each) => (
          <li key={each}>{each}</li>
        ))}
      </ul>
      {asked?.kind === "edit" && <SetDecisionHook {...context} hook={asked.hook} last={hook} onSecret={() => undefined} />}
      {asked?.kind === "delete" && <RemoveDecisionHook {...context} hook={asked.hook} />}
    </>
  );
}
