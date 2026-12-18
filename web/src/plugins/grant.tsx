/** What a plugin may do, replaced whole: it has only what its grant names. */
import { useQueries, useQuery } from "@tanstack/react-query";
import { useState } from "react";

import { answered, operator } from "../api/client.ts";
import { ChangeDialog, type Context } from "../components/dialog.tsx";
import { EventBoxes } from "../components/events.tsx";
import { Checked, field, Labelled } from "../components/form.tsx";
import { wrongSize } from "../lib/bytes.ts";
import { cn } from "../lib/cn.ts";
import { draftOf, grantOf, type Grant, type GrantDraft, type Plugin, wrongAbove0 } from "./describe.ts";

const HOOKS = {
  "": "No",
  deny: "Yes, and changes are refused while it has failed",
  allow: "Yes, and changes are made while it has failed",
};

// The projects and roles to choose from are read when the form opens, and not again.

/** The roles that are in every one of `projects`, as a grant's role must be. Each is read as
 * lib/reads.ts reads it. */
function useSharedRoles(projects: string[]) {
  return useQueries({
    queries: projects.map((project) => ({
      queryKey: ["roles", project],
      queryFn: () => answered(operator(project).GET("/v1/roles")),
      refetchInterval: false as const,
    })),
    combine: (reads) => {
      const [first = [], ...others] = reads.map(({ data }) => data?.roles.map((role) => role.name) ?? []);
      return first.filter((name) => others.every((names) => names.includes(name)));
    },
  });
}

const BUILT_IN = ["viewer", "operator", "admin"];

const Check = ({ label, checked, onChange }: { label: string; checked: boolean; onChange: (checked: boolean) => void }) => (
  <label className="flex min-w-0 cursor-pointer items-baseline gap-2">
    <input type="checkbox" className="translate-y-0.5 accent-primary" checked={checked} onChange={(event) => onChange(event.target.checked)} />
    <span className="min-w-0 break-words">{label}</span>
  </label>
);

const legend = "mb-1 text-xs text-ink-muted";
const box = "rounded-md border border-line px-3 py-2.5";

export function GrantPlugin({ plugin, csrf, onClose }: Context & { plugin: Plugin }) {
  const [draft, setDraft] = useState(() => draftOf(plugin.grant as Grant));
  const set = (changes: Partial<GrantDraft>) => setDraft({ ...draft, ...changes });
  const projects = useQuery({ queryKey: ["projects"], refetchInterval: false, queryFn: () => answered(operator(undefined).GET("/v1/projects")) });
  const shared = useSharedRoles(draft.projects);
  // One it was granted stays to be seen, though a project added here may lack it.
  const roles = [...new Set([...(draft.projects.length > 0 ? shared : BUILT_IN), ...(draft.role ? [draft.role] : [])])];
  const grant = grantOf(draft);
  return (
    <ChangeDialog
      title={`Grant ${plugin.name}`}
      project={undefined}
      onClose={onClose}
      className="w-[min(680px,94%)]"
      label="Save"
      ready={grant !== undefined}
      replaces={plugin.grant}
      refused={projects.error?.message}
      change={() =>
        operator(undefined).PUT("/v1/plugins/{name}/grant", {
          params: { path: { name: plugin.name } },
          headers: { "X-IoF-CSRF": csrf },
          body: grant!,
        })
      }
    >
      <p className="mb-3 text-ink-muted">
        It may do what is here and nothing else.{plugin.enabled && " Saving starts it again, and drops events and timers that wait."}
      </p>
      <fieldset className="mb-3">
        <legend className={legend}>Projects it acts in</legend>
        <div className={cn(box, "flex max-h-32 flex-wrap gap-x-5 gap-y-1.5 overflow-y-auto")}>
          {[...new Set([...(projects.data?.projects.map(({ name }) => name) ?? []), ...draft.projects])].map((name) => (
            <Check
              key={name}
              label={name}
              checked={draft.projects.includes(name)}
              onChange={(on) => set({ projects: on ? [...draft.projects, name] : draft.projects.filter((each) => each !== name) })}
            />
          ))}
        </div>
      </fieldset>
      <Labelled label="Role, with which it calls the API in them">
        <select className={field} value={draft.role} onChange={(event) => set({ role: event.target.value })}>
          <option value="">None: it calls nothing</option>
          {roles.map((role) => (
            <option key={role}>{role}</option>
          ))}
        </select>
      </Labelled>
      {draft.role !== "" && (
        <div className={cn(box, "-mt-1.5 mb-3 flex flex-col gap-1.5")}>
          <Check label="Only the flags it owns" checked={draft.own_flags} onChange={(own_flags) => set({ own_flags })} />
          <Check label="Only the devices of some groups" checked={draft.limited} onChange={(limited) => set({ limited })} />
          {draft.limited && (
            <Checked label="Groups, one a line" className="mb-0" wrong={draft.groups.trim() === "" && "Name at least one group."}>
              {(given) => (
                <textarea rows={3} spellCheck={false} className={cn(field, "block resize-y")} value={draft.groups} onChange={(event) => set({ groups: event.target.value })} {...given} />
              )}
            </Checked>
          )}
        </div>
      )}
      <EventBoxes legend="Events it hears" chosen={draft.events} onChange={(events) => set({ events })} />
      <div className="grid gap-x-4 sm:grid-cols-2">
        <div>
          <Checked label="Storage, such as 64 KiB" wrong={wrongSize(draft.storage)}>
            {(given) => (
              <input autoComplete="off" placeholder="None" className={field} value={draft.storage} onChange={(event) => set({ storage: event.target.value })} {...given} />
            )}
          </Checked>
          <div className="mb-3">
            <Check label="A clock and timers" checked={draft.clock} onChange={(clock) => set({ clock })} />
          </div>
        </div>
        <Labelled label="Hosts it may call, one a line">
          <textarea rows={3} spellCheck={false} placeholder="api.example.net" className={cn(field, "block resize-y font-mono")} value={draft.hosts} onChange={(event) => set({ hosts: event.target.value })} />
        </Labelled>
      </div>
      <Labelled label="Asked before a change that can turn a flag on">
        <select className={field} value={draft.hook} onChange={(event) => set({ hook: event.target.value as GrantDraft["hook"] })}>
          {Object.entries(HOOKS).map(([value, words]) => (
            <option key={value} value={value}>
              {words}
            </option>
          ))}
        </select>
      </Labelled>
      <div className="mb-3">
        <Check label="Its projects' field source, asked for device field values at each check-in" checked={draft.source} onChange={(source) => set({ source })} />
      </div>
      {draft.source && (
        <div className={cn(box, "-mt-1.5 mb-3 grid gap-x-4 sm:grid-cols-2")}>
          <Checked label="Most a check-in waits, in ms" className="mb-0" wrong={wrongAbove0(draft.sourceTimeout)}>
            {(given) => (
              <input inputMode="numeric" autoComplete="off" className={field} value={draft.sourceTimeout} onChange={(event) => set({ sourceTimeout: event.target.value })} {...given} />
            )}
          </Checked>
          <Checked label="Most calls at once" className="mb-0" wrong={wrongAbove0(draft.sourceConcurrent)}>
            {(given) => (
              <input inputMode="numeric" autoComplete="off" className={field} value={draft.sourceConcurrent} onChange={(event) => set({ sourceConcurrent: event.target.value })} {...given} />
            )}
          </Checked>
        </div>
      )}
    </ChangeDialog>
  );
}
