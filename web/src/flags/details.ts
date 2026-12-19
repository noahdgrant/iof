/** A flag's details: its value of each field the project gives its flags (design/fields.md). */

export interface Detail {
  name: string;
  /** None for a field the flag has no value of. */
  value: string | undefined;
}

/** Each of the project's flag fields, `defined`, in its order, with its value in `values`, then
 * any field `values` has that `defined` lacks, as one defined since the list was read. */
export function details(defined: string[] | undefined, values: Record<string, string>): Detail[] {
  const names = [...new Set([...(defined ?? []), ...Object.keys(values)])];
  return names.map((name) => ({ name, value: values[name] || undefined }));
}
