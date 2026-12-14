/** The boxes that choose events, for a webhook or a plugin's grant. */
import { EVENTS, EVENT_TYPES, type EventType } from "../lib/events.ts";

export function EventBoxes({ legend, chosen, onChange }: { legend: string; chosen: EventType[]; onChange: (chosen: EventType[]) => void }) {
  return (
    <fieldset className="mb-3">
      <legend className="mb-1 text-xs text-ink-muted">{legend}</legend>
      <div className="grid gap-x-4 gap-y-1.5 rounded-md border border-line px-3 py-2.5 sm:grid-cols-2">
        {EVENT_TYPES.map((event) => (
          <label key={event} className="flex min-w-0 cursor-pointer gap-2">
            <input
              type="checkbox"
              className="mt-1 self-start accent-primary"
              checked={chosen.includes(event)}
              onChange={({ target }) => onChange(EVENT_TYPES.filter((each) => (each === event ? target.checked : chosen.includes(each))))}
            />
            <span className="min-w-0">
              <span className="block font-mono text-xs leading-5 break-words">{event}</span>
              <span className="block text-xs text-ink-muted">{EVENTS[event]}</span>
            </span>
          </label>
        ))}
      </div>
    </fieldset>
  );
}
