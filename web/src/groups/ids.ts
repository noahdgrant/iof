/** Device IDs typed in or read from a file: plain text with one ID a line, or a CSV whose
 * column of IDs the person picks. */

/** A file read into rows of cells. A text file has one column. */
export interface Sheet {
  file: string;
  rows: string[][];
  columns: number;
  /** Whether the first row names the columns, and so holds no ID. */
  heading: boolean;
  /** The column the IDs are in, from 0. */
  column: number;
  /** What the first row says of each column. */
  names: string[];
}

/** What a heading of a column of device IDs says. */
const ID_HEADING = /^(device[ _-]?)?id$|^devices?$/i;

/** The rows of a CSV, as RFC 4180 has them: quoted cells may hold the separator, a quote
 * doubled and a line break. */
function rowsOf(text: string, separator: string): string[][] {
  const rows: string[][] = [];
  let row: string[] = [];
  let cell = "";
  let quoted = false;
  for (let at = 0; at < text.length; at++) {
    const char = text[at]!;
    if (quoted) {
      if (char !== '"') cell += char;
      else if (text[at + 1] === '"') {
        cell += '"';
        at++;
      } else quoted = false;
    } else if (char === '"' && cell === "") quoted = true;
    else if (char === separator) {
      row.push(cell);
      cell = "";
    } else if (char === "\n" || char === "\r") {
      if (char === "\r" && text[at + 1] === "\n") at++;
      rows.push([...row, cell]);
      row = [];
      cell = "";
    } else cell += char;
  }
  if (cell !== "" || row.length > 0) rows.push([...row, cell]);
  return rows.filter((each) => each.some((value) => value.trim() !== ""));
}

/** The separator of a CSV: a tab, a semicolon or a comma, whichever its first line has most of. */
function separatorOf(name: string, text: string): string {
  if (/\.tsv$/i.test(name)) return "\t";
  const first = text.slice(0, text.search(/\r|\n|$/));
  const most = ["\t", ";", ","].map((separator) => ({ separator, found: first.split(separator).length }));
  return most.reduce((best, each) => (each.found > best.found ? each : best)).separator;
}

/** Reads the file `name`, of the type `type`, whose text is `given`. */
export function sheetOf(name: string, type: string, given: string): Sheet {
  const text = given.replace(/^\uFEFF/, "");
  const table = /\.(csv|tsv)$/i.test(name) || /csv|tab-separated/.test(type);
  const rows = table ? rowsOf(text, separatorOf(name, text)) : text.split(/\r?\n|\r/).filter((line) => line.trim() !== "").map((line) => [line]);
  // Not spread into Math.max, which a fleet's rows would be too many arguments for.
  const columns = rows.reduce((most, row) => Math.max(most, row.length), 1);
  const names = Array.from({ length: columns }, (_, at) => rows[0]?.[at]?.trim() ?? "");
  const named = names.findIndex((each) => ID_HEADING.test(each));
  return {
    file: name,
    rows,
    columns,
    heading: table && (columns > 1 || named === 0),
    column: Math.max(0, named),
    names,
  };
}

/** Whether a device ID can hold `id`: a word, with no space or control character. */
// eslint-disable-next-line no-control-regex
const fits = (id: string) => !/[\s\u0000-\u001f\u007f]/.test(id);

/** The IDs typed in and those of the sheet's column, each once, and those refused. */
export function idsOf(typed: string, sheet?: Sheet): { ids: string[]; refused: string[] } {
  const fromSheet = sheet ? sheet.rows.slice(sheet.heading ? 1 : 0).map((row) => row[sheet.column] ?? "") : [];
  const all = [...new Set([...typed.split(/\r?\n|\r/), ...fromSheet].map((id) => id.trim()).filter(Boolean))];
  return { ids: all.filter(fits), refused: all.filter((id) => !fits(id)) };
}

/** Which of `ids` the group's `members` hold already, and which are new to it. */
export function sorted(ids: string[], members: string[]): { fresh: string[]; members: string[] } {
  const held = new Set(members);
  return { fresh: ids.filter((id) => !held.has(id)), members: ids.filter((id) => held.has(id)) };
}
