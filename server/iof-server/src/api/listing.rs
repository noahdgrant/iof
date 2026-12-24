//! A page of a list (IOF-318): the `limit`, `cursor`, `q`, `sort` and filter parameters,
//! and the query that answers which items the page holds. A route reads those items as it
//! reads its whole list, so a page shows each as the list does.
//!
//! A cursor holds the last item's place in the order, not a number of items to skip, so an
//! item added or removed between two pages moves no other onto both or neither. It is not
//! trusted: its values are bound to the query, whose filters still hold.

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use sqlx::{AnyConnection, AssertSqlSafe, Row};

use super::Error;

/// A value bound to the query, and a value of a column an item is placed by.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub(super) enum Key {
    Number(i64),
    Text(String),
}

impl From<&str> for Key {
    fn from(text: &str) -> Self {
        Key::Text(text.to_owned())
    }
}

/// A column of the table, and whether it holds numbers.
#[derive(Clone, Copy)]
pub(super) struct Column {
    pub(super) name: &'static str,
    pub(super) number: bool,
}

pub(super) const fn text(name: &'static str) -> Column {
    Column {
        name,
        number: false,
    }
}

pub(super) const fn number(name: &'static str) -> Column {
    Column { name, number: true }
}

/// What a list can be asked. Its SQL names the table `t`.
pub(super) struct List {
    pub(super) table: &'static str,
    /// The column that tells any two items apart, which places those a sort leaves level.
    pub(super) id: Column,
    /// Each `sort` the list takes and its column, the order with no `sort` first.
    pub(super) sorts: &'static [(&'static str, Column)],
    /// The text columns `q` searches.
    pub(super) searched: &'static [&'static str],
    /// What `q` searches in the rows of other tables that belong to an item: the item's key,
    /// the query that reads its key from each row, and the text column. The rows are read
    /// once, which costs a third of looking up those of each item.
    pub(super) searched_rows: &'static [(&'static str, &'static str, &'static str)],
}

/// The request's query, from which a route takes its filters before it asks for the page.
pub(super) struct Listing {
    list: List,
    parameters: Vec<(String, String)>,
    conditions: Vec<String>,
    binds: Vec<Key>,
}

/// The items of one page, in order.
pub(super) struct Page {
    pub(super) ids: Vec<Key>,
    /// The next page's cursor and the number of items on every page together, when a
    /// `limit` asked for a page.
    paged: Option<(Option<String>, i64)>,
}

impl Page {
    /// A page of the one item `id`, as a route that shows a single item reads it.
    pub(super) fn one(id: &str) -> Self {
        Self {
            ids: vec![Key::from(id)],
            paged: None,
        }
    }

    /// The answer that holds `items` under `name`.
    pub(super) fn answer(&self, name: &str, items: impl Serialize) -> Value {
        let mut answer = Map::new();
        answer.insert(name.to_owned(), json!(items));
        if let Some((next, total)) = &self.paged {
            answer.insert("total".to_owned(), json!(total));
            if let Some(next) = next {
                answer.insert("next_cursor".to_owned(), json!(next));
            }
        }
        Value::Object(answer)
    }

    /// Those of `items` that are on the page, in the page's order.
    pub(super) fn of<T>(&self, items: Vec<T>, id: impl Fn(&T) -> Key) -> Vec<T> {
        let mut items: Vec<(Key, Option<T>)> = items
            .into_iter()
            .map(|item| (id(&item), Some(item)))
            .collect();
        items.sort_by(|(a, _), (b, _)| order(a, b));
        self.ids
            .iter()
            .filter_map(|id| {
                let at = items.binary_search_by(|(held, _)| order(held, id)).ok()?;
                items[at].1.take()
            })
            .collect()
    }
}

fn order(a: &Key, b: &Key) -> std::cmp::Ordering {
    match (a, b) {
        (Key::Number(a), Key::Number(b)) => a.cmp(b),
        (Key::Text(a), Key::Text(b)) => a.cmp(b),
        (Key::Number(_), Key::Text(_)) => std::cmp::Ordering::Less,
        (Key::Text(_), Key::Number(_)) => std::cmp::Ordering::Greater,
    }
}

/// A cursor's parts: the sort it was given for, and the last item's sort value and ID.
#[derive(Serialize, Deserialize)]
struct Cursor(String, Key, Key);

impl Listing {
    pub(super) fn new(list: List, parameters: Vec<(String, String)>) -> Self {
        Self {
            list,
            parameters,
            conditions: Vec::new(),
            binds: Vec::new(),
        }
    }

    /// Takes the parameter `name`, or `None` when it is not given or empty.
    pub(super) fn take(&mut self, name: &str) -> Result<Option<String>, Error> {
        let mut found = self.taken(name);
        if found.len() > 1 {
            return Err(Error::BadRequest(format!(
                "the parameter \"{name}\" is given twice"
            )));
        }
        Ok(found.pop().filter(|value| !value.is_empty()))
    }

    /// Takes the parameter `name`, which may be given any number of times. An empty one asks
    /// nothing.
    pub(super) fn take_all(&mut self, name: &str) -> Vec<String> {
        let mut found = self.taken(name);
        found.retain(|value| !value.is_empty());
        found
    }

    fn taken(&mut self, name: &str) -> Vec<String> {
        let (found, kept) = std::mem::take(&mut self.parameters)
            .into_iter()
            .partition::<Vec<_>, _>(|(given, _)| given == name);
        self.parameters = kept;
        found.into_iter().map(|(_, value)| value).collect()
    }

    /// Takes the parameter `name`, which is `true` or `false` when it is given.
    pub(super) fn take_bool(&mut self, name: &str) -> Result<Option<bool>, Error> {
        match self.take(name)?.as_deref() {
            None => Ok(None),
            Some("true") => Ok(Some(true)),
            Some("false") => Ok(Some(false)),
            Some(_) => Err(Error::BadRequest(format!("{name} is true or false"))),
        }
    }

    /// Binds `value` and returns the placeholder that stands for it.
    pub(super) fn bind(&mut self, value: impl Into<Key>) -> String {
        self.binds.push(value.into());
        format!("${}", self.binds.len())
    }

    /// Binds `values` and returns a subquery of them.
    pub(super) fn bind_all(&mut self, values: &[String]) -> String {
        let values = serde_json::to_string(values).expect("a list of strings is JSON");
        let placeholder = self.bind(Key::Text(values));
        format!("(SELECT value FROM json_each({placeholder}))")
    }

    /// Holds every item of every page to have one of `ids` in `column`.
    pub(super) fn only_numbers(&mut self, column: &str, ids: &[i64]) {
        let ids: Vec<String> = ids.iter().map(i64::to_string).collect();
        let ids = self.bind_all(&ids);
        // Cast the values and not the column, so that the column's index serves.
        self.only(format!(
            "{column} IN (SELECT CAST(value AS BIGINT) FROM {ids} AS given)"
        ));
    }

    /// Holds every item of every page to `condition`, which is SQL whose values are all
    /// bound.
    pub(super) fn only(&mut self, condition: String) {
        self.conditions.push(format!("({condition})"));
    }

    /// Reads the page the parameters ask for, or every item when there is no `limit`.
    /// Refuses a parameter the route has not taken.
    pub(super) async fn page(mut self, connection: &mut AnyConnection) -> Result<Page, Error> {
        let limit = match self.take("limit")? {
            Some(limit) => Some(
                limit
                    .parse::<i64>()
                    .ok()
                    .filter(|limit| *limit > 0)
                    .ok_or_else(|| {
                        Error::BadRequest("limit is a whole number above 0".to_owned())
                    })?,
            ),
            None => None,
        };
        let cursor = self.take("cursor")?;
        if cursor.is_some() && limit.is_none() {
            return Err(Error::BadRequest("a cursor needs a limit".to_owned()));
        }
        if let Some(q) = self.take("q")? {
            // The database lowers only ASCII: SQLite has no more, and PostgreSQL's "C"
            // collation, which every text column has, does the same.
            let pattern = q
                .to_ascii_lowercase()
                .replace('\\', "\\\\")
                .replace('%', "\\%")
                .replace('_', "\\_");
            let pattern = self.bind(Key::Text(format!("%{pattern}%")));
            let holds =
                |column| format!("lower(coalesce({column}, '')) LIKE {pattern} ESCAPE '\\'");
            let columns = self.list.searched.iter().map(&holds);
            let rows =
                self.list.searched_rows.iter().map(|(key, rows, column)| {
                    format!("{key} IN ({rows} WHERE {})", holds(column))
                });
            let any: Vec<String> = columns.chain(rows).collect();
            self.only(any.join(" OR "));
        }
        let (sort, column, descending) = self.sort()?;
        if let Some((unknown, _)) = self.parameters.first() {
            return Err(Error::BadRequest(format!(
                "this list takes no parameter \"{unknown}\""
            )));
        }

        let total = match limit {
            Some(_) => {
                let sql = format!(
                    "SELECT count(*) FROM {} t{}",
                    self.list.table,
                    self.filter()
                );
                let row = self.query(sql).fetch_one(&mut *connection).await?;
                Some(row.try_get::<i64, _>(0)?)
            }
            None => None,
        };

        let id = self.list.id;
        let (direction, after) = if descending {
            ("DESC", "<")
        } else {
            ("ASC", ">")
        };
        if let Some(cursor) = cursor {
            let Cursor(_, value, last) = read(&cursor, &sort, column, id)?;
            let value = self.bind(value);
            let last = self.bind(last);
            self.only(format!(
                "{sorted} {after} {value} OR ({sorted} = {value} AND {id} {after} {last})",
                sorted = column.name,
                id = id.name,
            ));
        }
        let mut sql = format!(
            "SELECT {sorted}, {id} FROM {table} t{filter} \
             ORDER BY {sorted} {direction}, {id} {direction}",
            sorted = column.name,
            id = id.name,
            table = self.list.table,
            filter = self.filter(),
        );
        if let Some(limit) = limit {
            // One more than the page holds says whether another page follows.
            let more = self.bind(Key::Number(limit.saturating_add(1)));
            sql = format!("{sql} LIMIT {more}");
        }
        let rows = self.query(sql).fetch_all(connection).await?;

        let value = |row: &sqlx::any::AnyRow, at: usize, column: Column| {
            Ok::<Key, sqlx::Error>(if column.number {
                Key::Number(row.try_get(at)?)
            } else {
                Key::Text(row.try_get(at)?)
            })
        };
        let held = limit.map_or(rows.len(), |limit| {
            usize::try_from(limit).map_or(rows.len(), |limit| rows.len().min(limit))
        });
        let next = match rows[..held].last() {
            Some(row) if held < rows.len() => {
                let cursor = Cursor(sort, value(row, 0, column)?, value(row, 1, id)?);
                let cursor = serde_json::to_vec(&cursor).expect("a cursor is JSON");
                Some(URL_SAFE_NO_PAD.encode(cursor))
            }
            _ => None,
        };
        let ids = rows[..held]
            .iter()
            .map(|row| value(row, 1, id))
            .collect::<Result<_, _>>()?;
        Ok(Page {
            ids,
            paged: total.map(|total| (next, total)),
        })
    }

    /// The `sort` asked for, or the list's first: as given, its column, and whether it
    /// runs the other way round.
    fn sort(&mut self) -> Result<(String, Column, bool), Error> {
        let sorts = self.list.sorts;
        let given = self.take("sort")?.unwrap_or_else(|| sorts[0].0.to_owned());
        let (name, descending) = match given.strip_prefix('-') {
            Some(name) => (name, true),
            None => (given.as_str(), false),
        };
        let Some((_, column)) = sorts.iter().find(|(known, _)| *known == name) else {
            let names: Vec<&str> = sorts.iter().map(|(name, _)| *name).collect();
            let (last, rest) = names.split_last().expect("every list sorts by something");
            return Err(Error::BadRequest(format!(
                "this list sorts by {} or {last}, with a leading - for the other way round",
                rest.join(", ")
            )));
        };
        let column = *column;
        Ok((given, column, descending))
    }

    fn filter(&self) -> String {
        if self.conditions.is_empty() {
            return String::new();
        }
        format!(" WHERE {}", self.conditions.join(" AND "))
    }

    /// The query `sql` with every value bound so far. Only this module's and the routes'
    /// own words go into `sql`: what a request gives is bound.
    fn query(&self, sql: String) -> sqlx::query::Query<'_, sqlx::Any, sqlx::any::AnyArguments> {
        self.binds.iter().fold(
            sqlx::query(AssertSqlSafe(sql)),
            |query, bound| match bound {
                Key::Number(number) => query.bind(*number),
                Key::Text(text) => query.bind(text.as_str()),
            },
        )
    }
}

/// The cursor `text`, if it is one for `sort` over these columns.
fn read(text: &str, sort: &str, column: Column, id: Column) -> Result<Cursor, Error> {
    let fits = |value: &Key, column: Column| matches!(value, Key::Number(_)) == column.number;
    URL_SAFE_NO_PAD
        .decode(text)
        .ok()
        .and_then(|bytes| serde_json::from_slice::<Cursor>(&bytes).ok())
        .filter(|Cursor(given, value, last)| given == sort && fits(value, column) && fits(last, id))
        .ok_or_else(|| {
            Error::BadRequest("the cursor is not one this list gave for this sort".to_owned())
        })
}
