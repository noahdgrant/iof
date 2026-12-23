/** The command palette: finds things by part of their name, and offers the changes that apply
 * to the page shown (design/ui.md, "The keyboard"). It knows no area: the pages are the
 * rail's, what is searched is in `finds.ts`, and the changes are those the page's own
 * controls offer (offers.ts). It is rendered only while it is open, so it asks nothing of the
 * server before. */
import { useQueries } from "@tanstack/react-query";
import { useNavigate, useRouter } from "@tanstack/react-router";
import { Command } from "cmdk";
import { useState, type ReactNode } from "react";
import { flushSync } from "react-dom";

import type { Session } from "../api/client.ts";
import { Dialog } from "../components/dialog.tsx";
import { Kbd } from "../components/kbd.tsx";
import { FINDS } from "../finds.ts";
import { count } from "../lib/count.ts";
import { useProject } from "../lib/project.ts";
import { useSettled } from "../lib/settled.ts";
import { pagesFor, type RailPage } from "../shell/rail.ts";
import type { Find, Found, Place } from "./find.ts";
import { fits, holds } from "./match.ts";
import { useOffered } from "./offers.ts";

/** The most changes of the page shown at once, where a page has one for each of its rows. */
const CHANGES = 8;

type Answer = Awaited<ReturnType<Find["read"]>>;

/** The last answer of a kind, with what of it is shown. */
interface Kept {
  answer: Answer;
  found: Found[];
}

const choiceOf = (find: Find, { name }: Found) => `${find.kind} ${name}`;

/** What is searched for, with what the server found of each kind. What the search before
 * found stays until the next has its answer, as far as it fits what is typed, and what is
 * `chosen` stays after it too: Enter never opens another thing than the one shown as chosen. */
function useFound(session: Session, project: string | undefined, typed: string, chosen: string) {
  const settled = useSettled(typed);
  const [last, setLast] = useState<{ project: string | undefined; of: Record<string, Kept> }>({ project, of: {} });
  const before = last.project === project ? last.of : {};
  const finds = FINDS.filter((find) => find.shown(session));
  const asked = useQueries({
    queries: finds.map((find) => ({
      queryKey: ["find", project, find.kind, settled],
      enabled: settled !== "" && typed !== "",
      // Read once for what is typed, however long the palette stays open.
      refetchInterval: false as const,
      refetchOnWindowFocus: false,
      queryFn: () => find.read(project, settled),
    })),
  });
  const kept = { ...before };
  finds.forEach((find, at) => {
    const answer = asked[at]!.data;
    const had = before[find.kind];
    if (!answer || answer === had?.answer) return;
    const still = had?.found.find((each) => choiceOf(find, each) === chosen && holds(typed, each.name));
    const missing = still && !answer.found.some(({ name }) => name === still.name);
    kept[find.kind] = { answer, found: missing ? [...answer.found, still] : answer.found };
  });
  if (finds.some(({ kind }) => kept[kind] !== before[kind])) setLast({ project, of: kept });
  const waiting = typed !== "" && (typed !== settled || asked.some((each) => each.isFetching));
  const results = finds.map((find, at) => {
    const { data, error } = asked[at]!;
    const old = data === undefined || typed !== settled;
    const found = typed === "" ? [] : (kept[find.kind]?.found ?? []).filter(({ name }) => !old || holds(typed, name));
    const total = old ? found.length : data.total;
    return { find, found, more: total > found.length ? total : undefined, error: typed === "" ? null : error };
  });
  return { results, waiting };
}

const HEADING =
  "[&>[cmdk-group-heading]]:px-2.5 [&>[cmdk-group-heading]]:pt-2.5 [&>[cmdk-group-heading]]:pb-1 [&>[cmdk-group-heading]]:text-xs [&>[cmdk-group-heading]]:text-ink-muted";

const Group = ({ heading, children }: { heading: string; children: ReactNode }) => (
  <Command.Group heading={heading} className={HEADING}>
    {children}
  </Command.Group>
);

/** `value` tells it from every other choice shown. */
function Choice({ value, detail, onChoose, children }: { value: string; detail?: string; onChoose: () => void; children: ReactNode }) {
  return (
    <Command.Item
      value={value}
      onSelect={onChoose}
      className="flex min-h-9 scroll-my-8 cursor-pointer items-center gap-3 rounded-md px-2.5 py-1 data-[selected=true]:bg-surface-muted data-[selected=true]:shadow-[inset_3px_0_0_var(--primary)]"
    >
      <span className="mr-auto min-w-0 truncate">{children}</span>
      {detail && <span className="shrink-0 text-xs text-ink-muted">{detail}</span>}
    </Command.Item>
  );
}

/** `places` are the plugins' places the rail shows, which the palette offers with the pages. */
export function Palette({ session, places, onClose }: { session: Session; places: RailPage[]; onClose: () => void }) {
  const project = useProject();
  const navigate = useNavigate();
  const built = useRouter().routesByPath;
  const [given, setGiven] = useState("");
  const typed = given.trim();
  const [picked, setPicked] = useState("");
  // Until a person moves the choice, with the arrows or the pointer, the choice is the first
  // one shown, whichever search answered first; cmdk alone would keep the first of the first
  // answer, wherever the later ones put it.
  const [moved, setMoved] = useState(false);
  const { results, waiting } = useFound(session, project, typed, moved ? picked : "");
  const matching = useOffered().filter((offer) => fits(typed, offer));
  // With nothing typed they are the page's own few, all of which a person may want to see.
  const changes = typed === "" ? matching : matching.slice(0, CHANGES);
  const pages = pagesFor(session, built, places).filter(({ label }) => holds(typed, label));
  const projects =
    session.projects.length < 2 ? [] : session.projects.filter((name) => name !== session.project && typed !== "" && holds(typed, `project ${name}`));

  /** The palette is gone, and the focus back where it was, before what was chosen happens. */
  const close = () => flushSync(onClose);
  const go = ({ to, params, search }: Place, into: string | undefined) => {
    close();
    // The page gone to takes the focus (components/page-heading.tsx).
    (document.activeElement as HTMLElement | null)?.blur();
    void navigate({ to, params, search: { ...search, project: into } }).then(() => {
      if (document.activeElement === document.body) document.querySelector("h1")?.focus();
    });
  };

  const found = results.reduce((sum, { found }) => sum + found.length, 0);
  const first =
    (changes[0] && `change ${changes[0].id}`) ??
    (pages[0] && `page ${pages[0].to} ${pages[0].params?.plugin ?? ""}`) ??
    results.flatMap(({ find, found, more }) => [
      ...found.map((each) => choiceOf(find, each)),
      ...(found.length > 0 && more !== undefined ? [`all ${find.kind}`] : []),
    ])[0] ??
    (projects[0] && `project ${projects[0]}`) ??
    "";
  const chosen = moved ? picked : first;
  const shown = changes.length + pages.length + projects.length + found;
  const failed = results.flatMap(({ find, error }) => (error ? [`${find.kind}: ${error.message}`] : []));
  const cut = typed !== "" && matching.length > changes.length;
  return (
    <Dialog title="Command palette" light onClose={onClose} className="mt-[12vh] w-[min(600px,94%)] overflow-hidden p-0">
      <Command
        label="Find a flag, device, group or page, or a change to make"
        value={chosen}
        onValueChange={setPicked}
        onKeyDown={({ key }) => {
          if (["ArrowUp", "ArrowDown", "Home", "End", "PageUp", "PageDown"].includes(key)) setMoved(true);
        }}
        onPointerMove={() => setMoved(true)}
        shouldFilter={false}
        vimBindings={false}
        loop
      >
        <Command.Input
          data-start
          value={given}
          onValueChange={setGiven}
          placeholder="Find, or type a change"
          className="w-full border-b border-line bg-surface px-4 py-3 text-[15px] text-ink outline-none"
        />
        <Command.List label="Results" className="max-h-[min(420px,56vh)] overflow-y-auto px-1.5 pb-1.5 outline-none">
          {changes.length > 0 && (
            <Group heading="On this page">
              {changes.map((offer) => (
                <Choice
                  key={offer.id}
                  value={`change ${offer.id}`}
                  onChoose={() => {
                    close();
                    offer.run();
                  }}
                >
                  {offer.label}
                  {offer.of !== undefined && ` ${offer.of}`}
                </Choice>
              ))}
            </Group>
          )}
          {pages.length > 0 && (
            <Group heading="Pages">
              {pages.map(({ to, params, label }) => (
                <Choice key={`${to} ${params?.plugin ?? ""}`} value={`page ${to} ${params?.plugin ?? ""}`} onChoose={() => go({ to, params }, project)}>
                  {label}
                </Choice>
              ))}
            </Group>
          )}
          {results.map(
            ({ find, found, more }) =>
              found.length > 0 && (
                <Group key={find.kind} heading={find.kind}>
                  {found.map((each) => (
                    <Choice key={each.name} value={choiceOf(find, each)} detail={each.detail} onChoose={() => go(each.place, project)}>
                      {each.name}
                    </Choice>
                  ))}
                  {more !== undefined && (
                    <Choice value={`all ${find.kind}`} onChoose={() => go(find.list(typed), project)}>
                      <span className="text-primary">
                        All {count(more)} {find.kind.toLowerCase()}
                      </span>
                    </Choice>
                  )}
                </Group>
              ),
          )}
          {projects.length > 0 && (
            <Group heading="Projects">
              {projects.map((name) => (
                <Choice key={name} value={`project ${name}`} onChoose={() => go({ to: "/flags" }, name === session.default_project ? undefined : name)}>
                  {name}
                </Choice>
              ))}
            </Group>
          )}
        </Command.List>
      </Command>
      {failed.length > 0 && (
        <p role="alert" className="border-t border-line px-4 py-2 text-crit">
          {failed.join(". ")}
        </p>
      )}
      <div className="flex min-h-9 flex-wrap items-center gap-x-4 gap-y-1 border-t border-line px-4 py-1.5 text-xs text-ink-muted">
        <p role="status" className="mr-auto">
          {waiting
            ? "Searching…"
            : shown === 0
              ? "Nothing matches."
              : typed !== "" && `${count(shown)} ${shown === 1 ? "result" : "results"}${cut ? ", with more changes: type more to find them" : ""}`}
        </p>
        <span>
          <Kbd>↑</Kbd> <Kbd>↓</Kbd> Move
        </span>
        <span>
          <Kbd>Enter</Kbd> Choose
        </span>
        <span>
          <Kbd>Escape</Kbd> Close
        </span>
      </div>
    </Dialog>
  );
}
