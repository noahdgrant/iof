/** What each call of a plugin is held to, in place of what the plugin asks for. */
import { Checked, field } from "../components/form.tsx";
import { bytes, bytesIn, wholeIn, wrongSize, wrongTime } from "../lib/bytes.ts";
import { count } from "../lib/count.ts";
import type { Plugin } from "./describe.ts";

/** The limits as typed: one left empty is what the plugin asks for. */
export interface LimitsDraft {
  memory: string;
  time: string;
}

/** The limits a form gives, or nothing while one is not a limit. */
export function limitsOf({ memory, time }: LimitsDraft): { memory_bytes: number | null; call_timeout_ms: number | null } | undefined {
  const memory_bytes = memory.trim() ? bytesIn(memory) : null;
  const call_timeout_ms = time.trim() ? wholeIn(time) : null;
  return memory_bytes === undefined || call_timeout_ms === undefined ? undefined : { memory_bytes, call_timeout_ms };
}

/** The boxes of both limits. Empty ones show what `declared` asks for, once that is known. */
export function LimitBoxes(props: { draft: LimitsDraft; declared?: Plugin["declared"]; onChange: (draft: LimitsDraft) => void }) {
  const { draft, declared, onChange } = props;
  return (
    <div className="grid grid-cols-2 gap-x-4">
      <Checked label="Memory of a call, such as 64 MiB" wrong={wrongSize(draft.memory)}>
        {(given) => (
          <input
            autoComplete="off"
            placeholder={declared ? bytes(declared.memory_bytes) : "What it asks for"}
            className={field}
            value={draft.memory}
            onChange={(event) => onChange({ ...draft, memory: event.target.value })}
            {...given}
          />
        )}
      </Checked>
      <Checked label="Time of a call, in ms" wrong={wrongTime(draft.time)}>
        {(given) => (
          <input
            inputMode="numeric"
            autoComplete="off"
            placeholder={declared ? count(declared.call_timeout_ms) : "What it asks for"}
            className={field}
            value={draft.time}
            onChange={(event) => onChange({ ...draft, time: event.target.value })}
            {...given}
          />
        )}
      </Checked>
    </div>
  );
}
