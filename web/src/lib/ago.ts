/** A time in Unix milliseconds, as how long ago it was. */
export function ago(milliseconds: number, now = Date.now()): string {
  const past = Math.max(0, now - milliseconds) / 1000;
  const counted = (size: number, one: string, many: string) => {
    const count = Math.floor(past / size);
    return `${count} ${count === 1 ? one : many} ago`;
  };
  if (past < 60) return "just now";
  if (past < 3600) return counted(60, "min", "min");
  if (past < 86400) return counted(3600, "hour", "hours");
  if (past < 172800) return "yesterday";
  if (past < 604800) return counted(86400, "day", "days");
  return counted(604800, "week", "weeks");
}
