/** The changes of an import under what they mean, each group counted and its first few
 * listed: a file can hold a fleet, and no more is drawn than is asked for. */
import { useId, useState } from "react";

import { Button } from "../components/ui/button.tsx";
import { Versions } from "../flags/declared.tsx";
import { cn } from "../lib/cn.ts";
import { count } from "../lib/count.ts";
import type { Section } from "./changes.ts";

/** The rows listed at first, and at each press for more. */
const FIRST = 5;
const MORE = 50;

const TONES = { good: "text-good", warn: "text-warn", crit: "text-crit" } as const;

function Group({ number, title, tone, note, rows }: Section) {
  const [listed, setListed] = useState(FIRST);
  const heading = useId();
  return (
    <section aria-labelledby={heading} className="border-t border-line py-3 first:border-t-0 last:pb-0">
      <h3 id={heading} className="flex items-baseline gap-2 font-medium">
        <span className={cn("text-xl leading-6 font-semibold tabular-nums", tone && TONES[tone])}>{count(number)}</span> {title}
      </h3>
      {note && <p className="text-xs text-ink-muted">{note}</p>}
      <ul className="mt-1.5 flex flex-col gap-2">
        {rows.slice(0, listed).map((row) => (
          <li key={row.name} className="grid grid-cols-[1fr_auto] items-baseline gap-x-3">
            <b className="min-w-0 font-semibold break-words">{row.name}</b>
            <span className="text-xs text-ink-muted tabular-nums">line {row.line}</span>
            {row.says.map((words) => (
              <span key={words} className="col-span-2 min-w-0 text-xs break-words text-ink-muted">
                {words}
              </span>
            ))}
            {row.versions && (
              <div className="col-span-2 mt-1">
                <Versions versions={row.versions} />
              </div>
            )}
          </li>
        ))}
      </ul>
      {rows.length > listed && (
        <p className="mt-2 flex items-center gap-2.5 text-xs text-ink-muted">
          <Button className="min-h-7 px-2.5 py-0.5 text-xs" onClick={() => setListed(listed + MORE)}>
            Show more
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
