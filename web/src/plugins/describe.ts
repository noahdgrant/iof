/** Plugins in words, and their grant and settings as forms hold them (design/plugins.md). */
import type { components } from "../api/schema";
import type { Kind } from "../components/ui/badge.tsx";
import { bytes, bytesIn } from "../lib/bytes.ts";
import { count } from "../lib/count.ts";
import type { EventType } from "../lib/events.ts";

export type Plugin = components["schemas"]["Plugin"];
export type Publisher = components["schemas"]["Publisher"];
/** A grant with every part of it, as the API answers it. */
export type Grant = Required<components["schemas"]["PluginGrant"]>;

const STATES: Record<Plugin["state"], { words: string; kind: Kind }> = {
  running: { words: "Running", kind: "good" },
  failed: { words: "Failed", kind: "crit" },
  off: { words: "Off", kind: "neutral" },
};

export const state = (plugin: Plugin) => STATES[plugin.state];

/** Who signed a plugin, and how it stands out where that is not a publisher trusted now. */
export function signedBy(signed: Plugin["signed_by"]): { words: string; kind: Kind | undefined } {
  if (!signed) return { words: "Unsigned", kind: "warn" };
  return signed.trusted
    ? { words: signed.publisher, kind: undefined }
    : { words: `${signed.publisher}, no longer trusted`, kind: "crit" };
}

/** Whether it came from a repository's releases, which alone have versions to update to. */
export const released = (plugin: Plugin) => plugin.source?.startsWith("github:") ?? false;

/** The most a plugin's calls used of what each is held to. No call has run where both are
 * nothing, since a call that ran at all took a millisecond. */
export function uses({ used, memory_bytes, call_timeout_ms }: Plugin): { memory: string; time: string } {
  const memory = bytes(memory_bytes);
  const time = `${count(call_timeout_ms)} ms`;
  if (used.slowest_call_ms === 0 && used.peak_memory_bytes === 0) return { memory: `Up to ${memory}`, time: `Up to ${time}` };
  const [peak, unit] = bytes(used.peak_memory_bytes, true).split(" ");
  return {
    memory: `${peak}${memory.endsWith(` ${unit}`) ? "" : ` ${unit}`} of ${memory}`,
    time: `${count(used.slowest_call_ms)} of ${time}`,
  };
}

/** The part a plugin has in changes to flags, where it is granted one. */
export function bars({ decision_hook: hook, projects }: Grant): string | undefined {
  if (!hook) return undefined;
  const where = projects.length === 0 ? "no project" : projects.join(", ");
  return `Asked before changes in ${where}, which are ${hook.on_no_answer === "deny" ? "refused" : "made"} while it has failed`;
}

/** The part a plugin has in check-ins, where it is its projects' field source. */
export function supplies({ field_source: source, projects }: Grant): string | undefined {
  if (!source) return undefined;
  const where = projects.length === 0 ? "no project" : projects.join(", ");
  return `Asked for device field values at check-ins in ${where}, which wait up to ${count(source.timeout_ms)} ms, with at most ${count(source.max_concurrent)} at once`;
}

/** The role a plugin calls the API with and what that is limited to, where it has one. */
export function acts({ role, groups, own_flags }: Grant): { role: string; limits: string } | undefined {
  if (role === null) return undefined;
  const limits = [groups && `only the groups ${groups.join(", ")}`, own_flags && "only the flags it owns"];
  return { role, limits: limits.filter(Boolean).join(", ") };
}

/** What a person should know of who made a plugin before it runs. */
export function unproven(signed: Plugin["signed_by"]): string | undefined {
  if (!signed) return "It is unsigned: nothing shows who made it.";
  return signed.trusted ? undefined : `It was signed by ${signed.publisher}, who is no longer trusted.`;
}

/** A grant as its form holds it. */
export interface GrantDraft {
  projects: string[];
  role: string;
  /** Whether it is limited to `groups`, one a line. */
  limited: boolean;
  groups: string;
  own_flags: boolean;
  events: EventType[];
  storage: string;
  clock: boolean;
  hosts: string;
  hook: "" | "allow" | "deny";
  /** Whether it is its projects' field source, and how long a check-in waits and how many
   * calls run at once, as typed: neither has a default. */
  source: boolean;
  sourceTimeout: string;
  sourceConcurrent: string;
}

export const draftOf = (grant: Grant): GrantDraft => ({
  projects: grant.projects,
  role: grant.role ?? "",
  limited: grant.groups !== null,
  groups: grant.groups?.join("\n") ?? "",
  own_flags: grant.own_flags,
  events: grant.events,
  storage: grant.storage_bytes === null ? "" : bytes(grant.storage_bytes),
  clock: grant.clock,
  hosts: grant.hosts.join("\n"),
  hook: grant.decision_hook?.on_no_answer ?? "",
  source: grant.field_source !== null,
  sourceTimeout: grant.field_source?.timeout_ms.toString() ?? "",
  sourceConcurrent: grant.field_source?.max_concurrent.toString() ?? "",
});

/** A whole number from 1 as typed, or nothing. */
const above0 = (typed: string): number | undefined => (/^[1-9][0-9]*$/.test(typed.trim()) ? Number(typed.trim()) : undefined);

/** Why a typed number of a field source can't be one, or false. */
export const wrongAbove0 = (typed: string): string | false => above0(typed) === undefined && "Give a whole number from 1: IoF sets no default";

const linesIn = (typed: string) => [...new Set(typed.split("\n").map((line) => line.trim()).filter(Boolean))];

/** The grant a form holds, or nothing while a part of it is wrong. A form that limits the
 * plugin to groups and names none is not one for every device. */
export function grantOf(draft: GrantDraft): Grant | undefined {
  const storage = draft.storage.trim() === "" ? null : bytesIn(draft.storage);
  const limited = draft.role !== "" && draft.limited;
  const groups = limited ? linesIn(draft.groups) : null;
  if (storage === undefined || groups?.length === 0) return undefined;
  const timeout = above0(draft.sourceTimeout);
  const concurrent = above0(draft.sourceConcurrent);
  if (draft.source && (timeout === undefined || concurrent === undefined)) return undefined;
  return {
    projects: draft.projects,
    role: draft.role || null,
    groups,
    // A limit needs a role to limit.
    own_flags: draft.role !== "" && draft.own_flags,
    events: draft.events,
    storage_bytes: storage,
    clock: draft.clock,
    hosts: linesIn(draft.hosts),
    decision_hook: draft.hook ? { on_no_answer: draft.hook } : null,
    field_source: draft.source && timeout !== undefined && concurrent !== undefined ? { timeout_ms: timeout, max_concurrent: concurrent } : null,
  };
}

/** A plugin's settings as their form holds them: each it takes, empty where not set. */
export const blank = ({ settings, settings_schema }: Plugin): Record<string, string> =>
  Object.fromEntries(settings_schema.map(({ name }) => [name, settings[name] ?? ""]));

/** The settings a form gives: those left empty are not set. */
export const settingsOf = (typed: Record<string, string>): Record<string, string> =>
  Object.fromEntries(Object.entries(typed).filter(([, value]) => value !== ""));
