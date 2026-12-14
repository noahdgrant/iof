/** Unix milliseconds as a UTC date and time, `2026-12-01 00:00:00 UTC`. */
export function utc(milliseconds: number): string {
  return `${new Date(milliseconds).toISOString().slice(0, 19).replace("T", " ")} UTC`;
}
