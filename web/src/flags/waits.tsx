import { Snowflake } from "lucide-react";

/** In a dialog that changes a setting of a frozen flag: when that does something. */
export const Waits = () => (
  <p className="mt-2 flex items-center gap-1.5 text-warn">
    <Snowflake aria-hidden="true" className="size-4 shrink-0" />
    The flag is frozen, so this does nothing until it is unfrozen.
  </p>
);
