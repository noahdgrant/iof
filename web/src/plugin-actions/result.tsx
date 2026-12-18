/** What a plugin action answered, shown as its result's schema has it (schema.ts, `viewOf`). */
import { cn } from "../lib/cn.ts";
import type { View } from "./schema.ts";

const json = "m-0 font-mono text-xs break-words whitespace-pre-wrap";

export function Shown({ view, label }: { view: View; label: string }) {
  switch (view.kind) {
    case "plain":
      return <span className="break-words whitespace-pre-wrap">{view.text}</span>;
    case "json":
      return <pre className={json}>{view.text}</pre>;
    case "list":
      return (
        <ul className="list-inside list-disc">
          {view.items.map((item, at) => (
            <li key={at} className="break-words">
              {item}
            </li>
          ))}
        </ul>
      );
    case "facts":
      return (
        <dl className="grid gap-x-4 gap-y-1.5 sm:grid-cols-[minmax(6rem,12rem)_1fr]">
          {view.facts.map((fact) => (
            <div key={fact.label} className="contents">
              <dt className="text-xs text-ink-muted sm:pt-0.5">{fact.label}</dt>
              <dd className="min-w-0">
                <Shown view={fact.view} label={fact.label} />
              </dd>
            </div>
          ))}
        </dl>
      );
    case "table":
      return (
        // Focusable, so that the keyboard can scroll a table wider than its place.
        <div role="region" aria-label={label} tabIndex={0} className="overflow-x-auto rounded-md border border-line">
          <table className="w-full border-collapse text-left">
            <thead>
              <tr>
                {view.columns.map((column) => (
                  <th key={column} scope="col" className="border-b border-line px-2.5 py-1.5 text-xs font-medium whitespace-nowrap text-ink-muted">
                    {column}
                  </th>
                ))}
              </tr>
            </thead>
            <tbody>
              {view.rows.map((row, at) => (
                <tr key={at} className="[&:last-child>td]:border-b-0">
                  {row.map((cell, column) => (
                    <td key={column} className={cn("border-b border-line px-2.5 py-1.5 align-top", cell.kind === "json" && "min-w-40")}>
                      <Shown view={cell} label={view.columns[column]!} />
                    </td>
                  ))}
                </tr>
              ))}
            </tbody>
          </table>
        </div>
      );
  }
}
