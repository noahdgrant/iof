//! CSV as RFC 4180 has it, for the sources and the device map that read it: a header, then
//! rows, each cell quoted when it holds a comma, a quote or a line break.

use crate::Error;

/// A CSV file's header and rows.
pub struct Table {
    pub header: Vec<String>,
    pub rows: Vec<Row>,
}

/// A row, with the line it starts on.
pub struct Row {
    pub line: usize,
    pub cells: Vec<String>,
}

impl Table {
    /// Reads `text`, naming `what` it is in an error. Each row must have the header's
    /// number of cells, and the header must name each column once.
    pub fn parse(what: &str, text: &str) -> Result<Self, Error> {
        let bad = |line: usize, problem: &str| {
            Error::CannotRun(format!("{what}, line {line}: {problem}"))
        };
        let mut records = Vec::new();
        let mut cells = Vec::new();
        let mut cell = String::new();
        let mut quoted = false;
        let mut line = 1;
        let mut start = 1;
        let mut chars = text.trim_start_matches('\u{feff}').chars().peekable();
        while let Some(c) = chars.next() {
            match (quoted, c) {
                (true, '"') if chars.peek() == Some(&'"') => {
                    chars.next();
                    cell.push('"');
                }
                (true, '"') => quoted = false,
                (true, c) => {
                    if c == '\n' {
                        line += 1;
                    }
                    cell.push(c);
                }
                (false, '"') if cell.is_empty() => quoted = true,
                (false, '"') => return Err(bad(line, "a quote inside a cell that is not quoted")),
                (false, ',') => cells.push(std::mem::take(&mut cell)),
                (false, '\r') if chars.peek() == Some(&'\n') => {}
                (false, '\n') => {
                    cells.push(std::mem::take(&mut cell));
                    records.push((start, std::mem::take(&mut cells)));
                    line += 1;
                    start = line;
                }
                (false, c) => cell.push(c),
            }
        }
        if quoted {
            return Err(bad(start, "a quote that is never closed"));
        }
        if !cell.is_empty() || !cells.is_empty() {
            cells.push(cell);
            records.push((start, cells));
        }
        // A line with nothing on it is no row.
        records.retain(|(_, cells)| !(cells.len() == 1 && cells[0].is_empty()));
        let mut records = records.into_iter();
        let (_, header) = records
            .next()
            .ok_or_else(|| Error::CannotRun(format!("{what} is empty: it needs a header")))?;
        let header: Vec<String> = header
            .into_iter()
            .map(|name| name.trim().to_owned())
            .collect();
        for (index, name) in header.iter().enumerate() {
            if header[..index].contains(name) {
                return Err(bad(1, &format!("the column \"{name}\" is named twice")));
            }
        }
        let rows = records
            .map(|(line, cells)| {
                if cells.len() == header.len() {
                    Ok(Row { line, cells })
                } else {
                    Err(bad(
                        line,
                        &format!(
                            "{} cells, where the header has {}",
                            cells.len(),
                            header.len()
                        ),
                    ))
                }
            })
            .collect::<Result<_, _>>()?;
        Ok(Self { header, rows })
    }

    /// Where the column `name` is, if the header has it.
    pub fn column(&self, name: &str) -> Option<usize> {
        self.header.iter().position(|column| column == name)
    }
}

#[cfg(test)]
mod tests {
    use super::Table;

    #[test]
    fn quoted_cells_keep_commas_quotes_and_line_breaks() {
        let table =
            Table::parse("t", "a,b\r\n\"x,1\",\"say \"\"hi\"\"\"\n\n\"two\nlines\",z").unwrap();
        assert_eq!(table.header, ["a", "b"]);
        let rows: Vec<(usize, Vec<String>)> = table
            .rows
            .into_iter()
            .map(|row| (row.line, row.cells))
            .collect();
        assert_eq!(
            rows,
            [
                (2, vec!["x,1".to_owned(), "say \"hi\"".to_owned()]),
                (4, vec!["two\nlines".to_owned(), "z".to_owned()]),
            ]
        );
    }

    #[test]
    fn a_short_row_is_refused_naming_its_line() {
        let error = Table::parse("t", "a,b\n1,2\n3\n").err().unwrap();
        assert_eq!(
            error.to_string(),
            "t, line 3: 1 cells, where the header has 2"
        );
    }
}
