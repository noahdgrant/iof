/** Where an operator gives one field's value: a list of its choices when it has them, and a
 * box of text when it takes any (design/fields.md, "Choices"). */
import { field } from "../components/form.tsx";

export function FieldValue(props: {
  value: string;
  /** The values the field may take, or none for any. */
  choices: string[] | undefined;
  onChange: (value: string) => void;
  "data-start"?: true;
}) {
  const { value, choices, onChange } = props;
  if (!choices) {
    return (
      <input data-start={props["data-start"]} className={field} autoComplete="off" value={value} onChange={(event) => onChange(event.target.value)} />
    );
  }
  // A value the list read here lacks, as when it changed since, stays offered, so opening the
  // form changes none.
  const offered = value === "" || choices.includes(value) ? choices : [value, ...choices];
  return (
    <select data-start={props["data-start"]} className={field} value={value} onChange={(event) => onChange(event.target.value)}>
      <option value="">No value</option>
      {offered.map((choice) => (
        <option key={choice} value={choice}>
          {choice}
        </option>
      ))}
    </select>
  );
}
