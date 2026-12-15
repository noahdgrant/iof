/** A group's devices, a page at a time: each it lists or its conditions take in, those that
 * have not checked in yet among them. A list it holds can lose several at once. */
import { keepPreviousData, useQuery } from "@tanstack/react-query";
import { Link } from "@tanstack/react-router";
import { createColumnHelper } from "@tanstack/react-table";
import { useState } from "react";

import { answered, operator } from "../api/client.ts";
import type { components } from "../api/schema";
import { Ago } from "../components/ago.tsx";
import { ChangeButton } from "../components/change-button.tsx";
import { ListFilters, ListTable, useList, type Features } from "../components/list.tsx";
import { Badge } from "../components/ui/badge.tsx";
import { Button } from "../components/ui/button.tsx";
import { health, healthDetail } from "../devices/describe.ts";
import { count } from "../lib/count.ts";
import { one, PAGE_SIZE, text, type ListSearch } from "../lib/search.ts";
import type { Group } from "./conditions.ts";
import { RemoveDevices } from "./dialogs.tsx";

type Member = components["schemas"]["GroupMember"];

interface MembersSearch extends ListSearch {
  sort?: "id" | "-id";
}

const membersSearch = (given: Record<string, unknown>): MembersSearch => ({
  project: text(given.project),
  q: text(given.q),
  sort: one(["id", "-id"], given.sort),
  cursor: text(given.cursor),
});

const column = createColumnHelper<Features, Member>();

/** A box that chooses one row, or every row of the page. */
function Pick(props: { label: string; checked: boolean; mixed?: boolean; onChange: (checked: boolean) => void }) {
  const { label, checked, mixed = false, onChange } = props;
  return (
    <input
      type="checkbox"
      aria-label={label}
      className="size-4 cursor-pointer accent-primary align-middle"
      checked={checked}
      ref={(box) => {
        if (box) box.indeterminate = mixed;
      }}
      onChange={(event) => onChange(event.target.checked)}
    />
  );
}

const deviceColumns = (project: string | undefined) => [
  column.accessor("id", {
    header: "Device",
    cell: ({ row: { original } }) =>
      original.device ? (
        <Link
          to="/devices/$id"
          params={{ id: original.id }}
          search={{ project }}
          className="block truncate font-semibold text-primary no-underline hover:underline"
          title={original.id}
        >
          {original.id}
        </Link>
      ) : (
        <span className="block truncate font-semibold" title={original.id}>
          {original.id}
        </span>
      ),
  }),
  column.display({
    id: "health",
    header: "Health",
    cell: ({ row: { original } }) => {
      if (!original.device) return <Badge kind="neutral">Not checked in</Badge>;
      const { words, kind } = health(original.device);
      const detail = healthDetail(original.device);
      return (
        <>
          <Badge kind={kind}>{words}</Badge>
          {detail && (
            <span className="block truncate text-xs text-ink-muted" title={detail}>
              {detail}
            </span>
          )}
        </>
      );
    },
  }),
  column.display({
    id: "firmware",
    header: "Firmware",
    cell: ({ row: { original } }) => <span className="block truncate font-mono text-xs">{original.device?.firmware_version ?? "—"}</span>,
  }),
  column.display({
    id: "last_check_in",
    header: "Last check-in",
    cell: ({ row: { original } }) => (original.device ? <Ago at={original.device.last_check_in} /> : <span className="text-ink-muted">Never</span>),
  }),
];

const WIDTHS = { pick: "2.75rem", health: "28%", firmware: "16%", last_check_in: "16%" };

/** `removable` where the person may take devices off the group's list, which only a group
 * that lists its devices has. */
export function GroupMembers(props: { group: Group; removable: boolean; project: string | undefined; csrf: string }) {
  const { group, removable, project, csrf } = props;
  const list = useList(membersSearch);
  const { search } = list;
  const page = useQuery({
    queryKey: ["group-devices", group.name, search],
    queryFn: async () => {
      const query = { limit: PAGE_SIZE, q: search.q, sort: search.sort, cursor: search.cursor };
      const read = await answered(operator(project).GET("/v1/groups/{group}/devices", { params: { path: { group: group.name }, query } }));
      return { rows: read.devices, total: read.total ?? read.devices.length, next: read.next_cursor };
    },
    placeholderData: keepPreviousData,
  });
  // By ID, so that what is chosen stays chosen on another page or search.
  const [chosen, setChosen] = useState<string[]>([]);
  const [removing, setRemoving] = useState(false);
  // One taken off the list by someone else is no longer there to remove.
  const held = new Set(group.devices);
  const picked = chosen.filter((id) => held.has(id));
  const rows = page.data?.rows ?? [];
  const onPage = rows.filter(({ id }) => held.has(id)).map(({ id }) => id);
  const pickedOnPage = onPage.filter((id) => picked.includes(id));
  // Every device of the list as searched, which the group's own IDs hold: the server matches
  // ASCII letters in either case.
  const q = search.q?.toLowerCase();
  const matching = q === undefined ? group.devices : group.devices.filter((id) => id.toLowerCase().includes(q));
  const pageChosen = onPage.length > 0 && pickedOnPage.length === onPage.length;
  const more = pageChosen && matching.some((id) => !picked.includes(id));
  const choose = (ids: string[], on: boolean) => setChosen(on ? [...new Set([...picked, ...ids])] : picked.filter((id) => !ids.includes(id)));

  const pick = column.display({
    id: "pick",
    header: () => (
      <Pick
        label="Choose every device on this page"
        checked={pageChosen}
        mixed={pickedOnPage.length > 0 && pickedOnPage.length < onPage.length}
        onChange={(on) => choose(onPage, on)}
      />
    ),
    cell: ({ row: { original } }) =>
      held.has(original.id) && <Pick label={`Choose ${original.id}`} checked={picked.includes(original.id)} onChange={(on) => choose([original.id], on)} />,
  });
  const columns = column.columns(removable ? [pick, ...deviceColumns(project)] : deviceColumns(project));

  return (
    <>
      <ListFilters list={list} find="Find devices">
        {picked.length > 0 && (
          <span className="flex items-center gap-2">
            <span role="status" className="text-xs text-ink-muted">
              {count(picked.length)} chosen
            </span>
            {more && <Button onClick={() => choose(matching, true)}>Choose all {count(matching.length)} devices</Button>}
            <Button onClick={() => setChosen([])}>Clear</Button>
            <ChangeButton offer="Remove the chosen devices" variant="warning" onClick={() => setRemoving(true)}>
              Remove
            </ChangeButton>
          </span>
        )}
      </ListFilters>
      {page.isError && <p role="alert">{page.error.message}</p>}
      {page.isPending && <p>Loading…</p>}
      {page.data && (
        <ListTable
          list={list}
          name="Devices"
          page={page.data}
          stale={page.isPlaceholderData}
          columns={columns}
          rowKey={(member) => member.id}
          widths={WIDTHS}
          sorts={{ id: "id" }}
          unsorted="id"
          className="min-w-[40rem]"
          empty={search.q ? "No devices match." : "It holds no devices."}
          noun={(total) => (total === 1 ? "device" : "devices")}
        />
      )}
      {removing && (
        <RemoveDevices
          group={group}
          chosen={picked}
          project={project}
          csrf={csrf}
          onClose={() => setRemoving(false)}
          onDone={() => {
            setChosen([]);
            setRemoving(false);
          }}
        />
      )}
    </>
  );
}
