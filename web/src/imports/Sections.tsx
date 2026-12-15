/** The changes of an import under what they mean, each group counted and its first few
 * listed: a file can hold a fleet, and no more is drawn than is asked for. */
import { useId, useState } from "react";

import { Button } from "../components/ui/button.tsx";
import { Versions } from "../flags/declared.tsx";
import { cn } from "../lib/cn.ts";
import { count } from "../lib/count.ts";
import { inWords, MOST, type Say, type Section } from "./changes.ts";

/** The rows listed at first, and at each press for more. */
const FIRST = 5;
const MORE = 50;

const TONES = { good: "text-good", warn: "text-warn", crit: "text-crit" } as const;

/** How many of `all` are listed, and the button that lists more in steps, or the first few
 * again. It stays where it is, since it has the focus. */
function useSteps(first: number, all: number) {
  const [asked, setAsked] = useState(first);
  const listed = Math.min(asked, all);
  return { listed, rest: all - listed, step: () => setAsked(listed < all ? listed + MORE : first) };
}

/** A line of what happens. The names in it are all there to be read: those that leave a
 * group are in no file. */
function Line({ say }: { say: Say }) {
  const { before, names, after } = typeof say === "string" ? { before: say, names: [], after: "" } : say;
  const { listed, rest, step } = useSteps(MOST, names.length);
  return (
    <span className="col-span-2 min-w-0 text-xs break-words text-ink-muted">
      {before}
      {names.slice(0, listed).join(", ")}
      {names.length > MOST && (
        <>
          {rest > 0 ? " and " : " "}
          <button type="button" onClick={step} className="min-h-6 cursor-pointer rounded-sm text-primary underline underline-offset-2">
            {rest > 0 ? `${count(rest)} more` : "Show fewer"}
          </button>
        </>
      )}
      {after}
    </span>
  );
}

function Group({ number, title, tone, note, rows }: Section) {
  const { listed, rest, step } = useSteps(FIRST, rows.length);
  const heading = useId();
  return (
    <section aria-labelledby={heading} className="border-t border-line py-3 first:border-t-0">
      <h3 id={heading} className="flex items-baseline gap-2 font-medium">
        <span className={cn("text-xl leading-6 font-semibold tabular-nums", tone && TONES[tone])}>{count(number)}</span> {title}
      </h3>
      {note && <p className="text-xs text-ink-muted">{note}</p>}
      <ul className="mt-1.5 flex flex-col gap-2">
        {rows.slice(0, listed).map((row) => (
          <li key={row.name} className="grid grid-cols-[1fr_auto] items-baseline gap-x-3">
            <b className="min-w-0 font-semibold break-words">{row.name}</b>
            <span className="text-xs text-ink-muted tabular-nums">{row.line !== undefined && `line ${row.line}`}</span>
            {row.devices && <span className="col-span-2 tabular-nums">{row.devices}</span>}
            {row.says.map((say) => (
              <Line key={inWords(say)} say={say} />
            ))}
            {row.versions && (
              <div className="col-span-2 mt-1">
                <Versions versions={row.versions} />
              </div>
            )}
          </li>
        ))}
      </ul>
      {rows.length > FIRST && (
        <p className="mt-2 flex items-center gap-2.5 text-xs text-ink-muted">
          <Button className="min-h-7 px-2.5 py-0.5 text-xs" onClick={step}>
            {rest > 0 ? "Show more" : "Show fewer"}
          </Button>
          {count(listed)} of {count(rows.length)} shown
        </p>
      )}
    </section>
  );
}

export const Sections = ({ sections }: { sections: Section[] }) => (
  // Focusable, so that the keyboard can scroll it.
  <div role="region" aria-label="Changes" tabIndex={0} className="mt-3 max-h-[min(34rem,55vh)] overflow-y-auto rounded-lg border border-line px-3.5">
    {sections.map((section) => (
      <Group key={section.kind} {...section} />
    ))}
  </div>
);
