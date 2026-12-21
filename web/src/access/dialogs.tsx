/** The changes to who may do what: a person's or a key's level, making and revoking keys,
 * and who is a system admin. */
import { useQuery } from "@tanstack/react-query";
import { useId, useState } from "react";

import { answered, operator, type Level, type Session } from "../api/client.ts";
import type { components } from "../api/schema";
import { ChangeDialog, type Context } from "../components/dialog.tsx";
import { field, Labelled } from "../components/form.tsx";
import { levelWords } from "../lib/person.ts";
import { LEVELS, type Holder, type Key, type Person } from "./describe.ts";

type Asked = Context & { session: Session };

/** The three levels of a project, each with what it may do, all shown. */
export function LevelChoice({ level, onPick }: { level: Level | undefined; onPick: (level: Level) => void }) {
  const name = useId();
  return (
    <fieldset className="mb-3 grid gap-2">
      <legend className="mb-1 text-xs text-ink-muted">Level</legend>
      {(Object.entries(LEVELS) as [Level, { says: string }][]).map(([each, { says }], index) => (
        <label
          key={each}
          className="flex cursor-pointer gap-2.5 rounded-lg border border-line p-2.5 hover:border-primary has-checked:border-primary has-checked:bg-surface-hover has-checked:ring-1 has-checked:ring-primary"
        >
          <input
            type="radio"
            name={name}
            className="mt-1 self-start accent-primary"
            data-start={(level === undefined ? index === 0 : level === each) || undefined}
            aria-labelledby={`${name}-${each}`}
            aria-describedby={`${name}-${each}-says`}
            checked={level === each}
            onChange={() => onPick(each)}
          />
          <span>
            <b id={`${name}-${each}`} className="block font-semibold">
              {levelWords(each)}
            </b>
            <span id={`${name}-${each}-says`} className="block text-xs text-ink-muted">
              {says}
            </span>
          </span>
        </label>
      ))}
    </fieldset>
  );
}

/** The level `holder` has now, which its row may no longer be on the page to say. */
function useLast(kind: "person" | "key", holder: Holder & { id: number; name: string }, project: string | undefined) {
  const query = { q: holder.name };
  const { data } = useQuery({
    queryKey: ["access", project, kind, holder.id],
    gcTime: 0,
    queryFn: async () => {
      const held: (Holder & { id: number })[] =
        kind === "person"
          ? (await answered(operator(project).GET("/v1/people", { params: { query } }))).people
          : (await answered(operator(project).GET("/v1/keys", { params: { query: { ...query, revoked: "false" } } }))).keys;
      return held.find(({ id }) => id === holder.id) ?? null;
    },
  });
  const now = data === undefined ? holder : data;
  return now && { level: now.level };
}

/** Sets the level of a person or a key in the project, starting with the one it has. */
export function SetAccess({ person, operatorKey, project, csrf, onClose }: Asked & { person?: Person; operatorKey?: Key }) {
  const holder = (person ?? operatorKey)!;
  const [level, setLevel] = useState<Level | undefined>(holder.level ?? undefined);
  const last = useLast(person ? "person" : "key", holder, project);
  const at = { params: { path: { id: holder.id } }, headers: { "X-IoF-CSRF": csrf }, body: { level: level! } };
  return (
    <ChangeDialog
      title={`Set the access of ${holder.name}`}
      project={project}
      onClose={onClose}
      label="Save"
      ready={level !== undefined && level !== holder.level}
      replaces={last}
      change={() => (person ? operator(project).PUT("/v1/people/{id}/access", at) : operator(project).PUT("/v1/keys/{id}/access", at))}
    >
      <LevelChoice level={level} onPick={setLevel} />
      {person?.access_from === "provider" && person.level !== null && (
        <p className="text-warn">Their access comes from the identity provider. Once set here, signing in no longer changes it.</p>
      )}
    </ChangeDialog>
  );
}

type Kind = "operator" | "connector";

const KINDS: Record<Kind, { label: string; says: string }> = {
  operator: { label: "Operator", says: "Calls the operator API, as a script or a person's iof does." },
  connector: { label: "Connector", says: "Makes the check-in call for devices, and no other." },
};

/** Makes a key. `onMade` is given the key itself, which nothing shows again. */
export function CreateKey({ project, csrf, onClose, onMade }: Asked & { onMade: (made: components["schemas"]["NewKeyCreated"]) => void }) {
  const [typed, setTyped] = useState("");
  const [kind, setKind] = useState<Kind>("operator");
  const [level, setLevel] = useState<Level>();
  const name = typed.trim();
  const kinds: Kind[] = ["operator", "connector"];
  const body = kind === "operator" ? { name, kind, level: level! } : { name, kind };
  return (
    <ChangeDialog<components["schemas"]["NewKeyCreated"]>
      title="Create key"
      project={project}
      onClose={onClose}
      label="Create"
      ready={name !== "" && (kind !== "operator" || level !== undefined)}
      change={() => operator(project).POST("/v1/keys", { headers: { "X-IoF-CSRF": csrf }, body })}
      onSecret={onMade}
    >
      <Labelled label="Name">
        <input
          data-start
          required
          autoComplete="off"
          className={field}
          value={typed}
          onChange={(event) => setTyped(event.target.value)}
          placeholder="nightly-build"
        />
      </Labelled>
      <Labelled label="Kind" className="mb-1">
        <select className={field} value={kind} onChange={(event) => setKind(event.target.value as Kind)}>
          {kinds.map((each) => (
            <option key={each} value={each}>
              {KINDS[each].label}
            </option>
          ))}
        </select>
      </Labelled>
      <p className="mb-3 text-xs text-ink-muted">{KINDS[kind].says}</p>
      {kind === "operator" && <LevelChoice level={level} onPick={setLevel} />}
    </ChangeDialog>
  );
}

export function RevokeKey({ revoked, project, csrf, onClose }: Asked & { revoked: Key }) {
  return (
    <ChangeDialog
      title={`Revoke ${revoked.name}`}
      project={revoked.system_admin ? undefined : project}
      onClose={onClose}
      label="Revoke"
      danger
      change={() => operator(project).DELETE("/v1/keys/{id}", { params: { path: { id: revoked.id } }, headers: { "X-IoF-CSRF": csrf } })}
    >
      <p>
        Every request that uses it is refused from now on, and it can't be restored.
        {revoked.kind === "connector" && " Devices that check in through it keep the flags they have until their connector gets another key."}
      </p>
    </ChangeDialog>
  );
}

/** Makes a person a system admin, or stops them being one. */
export function SetSystemAdmin({ person, project, csrf, onClose }: Asked & { person: Person }) {
  const made = !person.system_admin;
  return (
    <ChangeDialog
      title={made ? `Make ${person.name} a system admin` : `Remove ${person.name} as a system admin`}
      project={undefined}
      onClose={onClose}
      label={made ? "Make system admin" : "Remove"}
      danger={!made}
      change={() =>
        operator(project).PUT("/v1/people/{id}/system-admin", {
          params: { path: { id: person.id } },
          headers: { "X-IoF-CSRF": csrf },
          body: { system_admin: made },
        })
      }
    >
      <p>
        {made
          ? "They are a project admin in every project, and manage the server: its projects, its plugins and who is a system admin."
          : "They keep the level they were given in each project, and have none where they were given none."}
      </p>
    </ChangeDialog>
  );
}
