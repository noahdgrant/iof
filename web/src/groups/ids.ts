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

/** How the heading of a column of device IDs starts. */
const ID_HEADING = /^(device|serial|id\b|ids\b|identifier|endpoint|imei|mac\b|uuid|eui)/i;

const hasDigit = (text: string) => /\d/.test(text);

/** Whether the first row's cell of `column` reads as a heading: no digit, where the IDs
 * under it have them or it names what device IDs are called. */
export function headingIn(rows: string[][], column: number): boolean {
  const [first, ...rest] = rows.map((row) => row[column]?.trim() ?? "");
  if (first === undefined || first === "" || hasDigit(first)) return false;
  const under = rest.filter(Boolean);
  return ID_HEADING.test(first) || (under.length > 0 && under.filter(hasDigit).length * 2 >= under.length);
}

/** The column the IDs are likely in: one headed as IDs are, or else the first whose cells
 * mostly hold digits, as IDs do. */
function columnOf(rows: string[][], columns: number): number {
  const named = rows[0]?.findIndex((cell) => ID_HEADING.test(cell.trim())) ?? -1;
  if (named >= 0) return named;
  const numbered = Array.from({ length: columns }, (_, at) => at).find((at) => {
    const cells = rows.map((row) => row[at]?.trim() ?? "").filter(Boolean);
    return cells.length > 0 && cells.filter(hasDigit).length * 2 > cells.length;
  });
  return numbered ?? 0;
}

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

/** The separator of a CSV: a tab, a semicolon or a comma, whichever is in the most of its
 * first lines, since a first line can have one cell where others have more. */
function separatorOf(name: string, text: string): string {
  if (/\.tsv$/i.test(name)) return "\t";
  const lines = text.split(/\r?\n|\r/, 200).filter((line) => line.trim() !== "");
  const found = ["\t", ";", ","].map((separator) => ({ separator, lines: lines.filter((line) => line.includes(separator)).length }));
  return found.reduce((best, each) => (each.lines > best.lines ? each : best), { separator: ",", lines: 0 }).separator;
}

/** Reads the file `name`, of the type `type`, whose text is `given`. */
export function sheetOf(name: string, type: string, given: string): Sheet {
  const text = given.replace(/^\uFEFF/, "");
  const table = /\.(csv|tsv)$/i.test(name) || /csv|tab-separated/.test(type);
  const rows = table
    ? rowsOf(text, separatorOf(name, text))
    : text
        .split(/\r?\n|\r/)
        .filter((line) => line.trim() !== "")
        .map((line) => [line]);
  // Not spread into Math.max, which a fleet's rows would be too many arguments for.
  const columns = rows.reduce((most, row) => Math.max(most, row.length), 1);
  const names = Array.from({ length: columns }, (_, at) => rows[0]?.[at]?.trim() ?? "");
  const column = columnOf(rows, columns);
  return { file: name, rows, columns, heading: headingIn(rows, column), column, names };
}

/** Whether `id` holds a control character, which no device ID can. */
// eslint-disable-next-line no-control-regex
const controlled = (id: string) => /[\u0000-\u001f\u007f]/.test(id);

/** The IDs typed in and those of the sheet's column, each once; those refused; and those of
 * `ids` with a space in them, which a device ID can hold but a line of a table read as text
 * does too. */
export function idsOf(typed: string, sheet?: Sheet): { ids: string[]; refused: string[]; spaced: string[] } {
  const fromSheet = sheet ? sheet.rows.slice(sheet.heading ? 1 : 0).map((row) => row[sheet.column] ?? "") : [];
  const all = [...new Set([...typed.split(/\r?\n|\r/), ...fromSheet].map((id) => id.trim()).filter(Boolean))];
  const ids = all.filter((id) => !controlled(id));
  return { ids, refused: all.filter(controlled), spaced: ids.filter((id) => /\s/.test(id)) };
}

/** Which of `ids` the group's `members` hold already, and which are new to it. */
export function sorted(ids: string[], members: string[]): { fresh: string[]; members: string[] } {
  const held = new Set(members);
  return { fresh: ids.filter((id) => !held.has(id)), members: ids.filter((id) => held.has(id)) };
}

/** The IDs a search finds, as the server finds them: it lowers only the letters A to Z, so
 * "Äpfel-1" is not found by "ä". */
export function matching(ids: string[], q: string | undefined): string[] {
  if (q === undefined) return ids;
  const lower = (s: string) => s.replace(/[A-Z]/g, (c) => c.toLowerCase());
  const wanted = lower(q);
  return ids.filter((id) => lower(id).includes(wanted));
}
