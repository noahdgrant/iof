/** Who owns a flag, and adding and removing an owner (design/roles.md). */
import { useQuery } from "@tanstack/react-query";
import { useState } from "react";

import { answered, operator, type Session } from "../api/client.ts";
import { ChangeButton } from "../components/change-button.tsx";
import { ChangeDialog, type Context } from "../components/dialog.tsx";
import { field, Labelled } from "../components/form.tsx";
import { SectionHeading } from "../components/page-heading.tsx";
import { cn } from "../lib/cn.ts";
import { may } from "../lib/person.ts";
import { useTeams } from "../lib/reads.ts";
import { useSettled } from "../lib/settled.ts";
import type { Flag } from "./describe.ts";

export type Owner = Flag["owners"][number];
export type Kind = "team" | "person" | "key";

export const KINDS: Record<Owner["kind"], string> = { team: "Team", person: "Person", key: "Key", plugin: "Plugin" };

export function Owners(props: { flag: Flag; changes: boolean; onAdd: () => void; onRemove: (owner: Owner) => void }) {
  const { flag, changes, onAdd, onRemove } = props;
  return (
    <section aria-label="Owners" className="flex flex-col gap-3">
      <div className="flex min-h-8 items-end gap-2.5">
        <div className="mr-auto">
          <SectionHeading>Owners</SectionHeading>
        </div>
        {changes && (
          <ChangeButton offer="Add owner" onClick={onAdd}>
            Add owner
          </ChangeButton>
        )}
      </div>
      <div className="rounded-lg border border-line bg-surface">
        {flag.owners.length === 0 && <p className="px-4 py-2.5">It has no owner.</p>}
        <ul>
          {flag.owners.map((owner) => (
            <li key={`${owner.kind} ${owner.id}`} className="flex min-h-10 items-center gap-2.5 border-b border-line px-4 py-1.5 last:border-b-0">
              <span className="mr-auto min-w-0 break-words">
                {owner.name} <span className="text-xs text-ink-muted">{KINDS[owner.kind]}</span>
              </span>
              {changes && (
                <ChangeButton
                  offer="Remove owner"
                  of={owner.name}
                  className="min-h-7 px-2.5 py-0.5 text-xs"
                  aria-label={`Remove ${owner.name}`}
                  onClick={() => onRemove(owner)}
                >
                  Remove
                </ChangeButton>
              )}
            </li>
          ))}
        </ul>
      </div>
    </section>
  );
}

/** How many people or keys a search answers. */
const FOUND = 20;

interface Found {
  id: number;
  name: string;
  /** What tells it from another of the same name. */
  detail: string;
}

/** The teams, people or keys whose name holds what is typed. `reads` is whether the person
 * may list that kind. */
export function useFound(kind: Kind, typed: string, project: string | undefined, reads: boolean) {
  const teams = useTeams(project, { enabled: kind === "team" });
  const others = useQuery({
    queryKey: ["owners", project, kind, typed],
    enabled: reads && kind !== "team",
    refetchInterval: false,
    // Never those of another kind, whose IDs would name someone else.
    placeholderData: (before, query) => (query?.queryKey[1] === project && query?.queryKey[2] === kind ? before : undefined),
    queryFn: async (): Promise<{ found: Found[]; more: boolean }> => {
      const query = { q: typed || undefined, limit: FOUND, sort: "name" as const };
      const named = ({ id, name }: { id: number; name: string }) => ({ id, name, detail: `ID ${id}` });
      if (kind === "person") {
        const { people, next_cursor } = await answered(operator(project).GET("/v1/people", { params: { query } }));
        return { found: people.map(named), more: next_cursor !== undefined };
      }
      const { keys, next_cursor } = await answered(operator(project).GET("/v1/keys", { params: { query: { ...query, revoked: "false" } } }));
      // A connector's key changes no flag.
      return { found: keys.filter((key) => key.kind === "operator").map(named), more: next_cursor !== undefined };
    },
  });
  if (kind !== "team") return { ...others.data, error: others.error };
  const found = teams.data?.teams
    .filter(({ name }) => name.toLowerCase().includes(typed.toLowerCase()))
    .map(({ id, name, members }) => ({ id, name, detail: `${members.length} ${members.length === 1 ? "member" : "members"}` }));
  return { found, more: false, error: teams.error };
}

const NONE = { team: "No teams", person: "No people", key: "No keys" } as const;

/** Adds one owner: picked from those a search finds, or by its ID where the person may not
 * list them. */
export function AddOwner({ flag, session, project, csrf, onClose }: Context & { flag: Flag; session: Session }) {
  const [kind, setKind] = useState<Kind>("team");
  const [typed, setTyped] = useState("");
  const [picked, setPicked] = useState<number>();
  const reads = kind === "team" || may(session, kind === "person" ? "people.manage" : "keys.manage");
  const { found, more, error } = useFound(kind, useSettled(typed.trim()), project, reads);
  const offered = found?.filter(({ id }) => !flag.owners.some((owner) => owner.kind === kind && owner.id === id));
  // One the search no longer shows is not added unseen.
  const id = reads ? offered?.find((each) => each.id === picked)?.id : /^\d+$/.test(typed.trim()) ? Number(typed) : undefined;
  return (
    <ChangeDialog
      title={`Add an owner to ${flag.name}`}
      project={project}
      onClose={onClose}
      label="Add"
      ready={id !== undefined}
      refused={error?.message}
      change={() =>
        operator(project).PUT("/v1/flags/{name}/owners/{kind}/{id}", {
          params: { path: { name: flag.name, kind, id: id! } },
          headers: { "X-IoF-CSRF": csrf },
        })
      }
    >
      <p className="mb-3 text-ink-muted">An owner can change the flag as an editor, who changes only the flags they or their teams own.</p>
      <fieldset className="mb-3 flex flex-wrap gap-4">
        <legend className="sr-only">Kind of owner</legend>
        {(["team", "person", "key"] as const).map((each) => (
          <label key={each} className="flex min-h-7 cursor-pointer items-center gap-1.5">
            <input
              type="radio"
              name="kind"
              className="accent-primary"
              data-start={each === "team" || undefined}
              checked={kind === each}
              onChange={() => {
                setKind(each);
                setTyped("");
                setPicked(undefined);
              }}
            />
            {KINDS[each]}
          </label>
        ))}
      </fieldset>
      {reads ? (
        <>
          <input
            type="search"
            aria-label="Search"
            placeholder="Search"
            autoComplete="off"
            className={cn(field, "mt-0 rounded-b-none")}
            value={typed}
            onChange={(event) => setTyped(event.target.value)}
            // It searches, and does not make the dialog's change.
            onKeyDown={(event) => event.key === "Enter" && event.preventDefault()}
          />
          <div role="radiogroup" aria-label={KINDS[kind]} className="h-40 overflow-y-auto rounded-b-md border border-t-0 border-outline py-1">
            {offered?.map((each) => (
              <label key={each.id} className="flex min-h-7 cursor-pointer items-center gap-2 px-2.5 hover:bg-surface-hover">
                <input type="radio" name="owner" className="shrink-0 accent-primary" checked={picked === each.id} onChange={() => setPicked(each.id)} />
                <span className="truncate" title={each.name}>
                  {each.name}
                </span>
                <span className="text-xs whitespace-nowrap text-ink-muted">{each.detail}</span>
              </label>
            ))}
            {offered?.length === 0 && !more && (
              <p className="px-2.5 py-1 text-ink-muted">
                {NONE[kind]} {typed.trim() ? "match." : "to add."}
              </p>
            )}
            {more && <p className="px-2.5 py-1 text-xs text-ink-muted">Search to find more.</p>}
          </div>
        </>
      ) : (
        <Labelled label={`ID of the ${kind}`}>
          <input
            required
            inputMode="numeric"
            autoComplete="off"
            className={cn(field, "font-mono")}
            value={typed}
            onChange={(event) => setTyped(event.target.value)}
          />
        </Labelled>
      )}
    </ChangeDialog>
  );
}

export function RemoveOwner({ flag, owner, project, csrf, onClose }: Context & { flag: Flag; owner: Owner }) {
  const last = flag.owners.length === 1;
  return (
    <ChangeDialog
      title={`Remove the owner ${owner.name}`}
      project={project}
      onClose={onClose}
      label="Remove"
      danger
      change={() =>
        operator(project).DELETE("/v1/flags/{name}/owners/{kind}/{id}", {
          params: { path: { name: flag.name, kind: owner.kind, id: owner.id } },
          headers: { "X-IoF-CSRF": csrf },
        })
      }
    >
      <p>Whoever could change the flag only because of this ownership no longer can.</p>
      {last && <p className="mt-2 text-warn">The flag then has no owner.</p>}
    </ChangeDialog>
  );
}
