/** A field's choices in a table's cell (design/fields.md, "Choices"). */
import { noChoices, type Field } from "./fields.ts";

/** A field's choices as values on one line, or why it has none. */
export function Choices({ field }: { field: Field }) {
  const none = noChoices(field);
  if (none) return <span className="text-xs text-ink-muted">{none}</span>;
  if (!field.choices) return <span className="text-ink-muted">Any text</span>;
  return (
    <span className="flex flex-wrap gap-1">
      {field.choices.map((choice) => (
        <code key={choice} className="whitespace-nowrap rounded bg-surface-muted px-1.5 font-mono text-xs">
          {choice}
        </code>
      ))}
    </span>
  );
}
