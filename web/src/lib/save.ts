/** How long a file is kept for the browser to save. */
const SAVING_MS = 60_000;

/** Has the browser save `file` as `name`. */
export function save(file: Blob, name: string) {
  const link = document.createElement("a");
  link.href = URL.createObjectURL(file);
  link.download = name;
  link.click();
  setTimeout(() => URL.revokeObjectURL(link.href), SAVING_MS);
}
