/** A team's members as its form holds them: keys and people by their IDs. */
import type { components } from "../api/schema";
import type { Pickable } from "../components/member-picker.tsx";

export type Team = components["schemas"]["Team"];
type Member = components["schemas"]["Member"];
export type Kind = Member["kind"];

/** The members added by hand, which are those a person sets. */
export const byHand = (team: Team, kind: Kind): Pickable[] =>
  team.members.filter((member) => member.by_hand && member.kind === kind).map(({ id, name }) => ({ id: String(id), name, detail: `ID ${id}` }));

/** The IDs typed in where the names are not the person's to read, or nothing where one is no ID. */
export function idsTyped(typed: string): string[] | undefined {
  const ids = typed.split(/[\s,]+/).filter(Boolean);
  return ids.every((id) => /^[1-9][0-9]*$/.test(id)) ? ids : undefined;
}

/** The body of `PUT /v1/teams/{id}/members`, each member once. */
export const membersOf = (people: string[], keys: string[]) =>
  (
    [
      ["person", people],
      ["key", keys],
    ] as const
  ).flatMap(([kind, ids]) => [...new Set(ids)].map((id) => ({ kind, id: Number(id) })));
