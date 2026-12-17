//! A condition's expression, read as the devices it selects. An expression is elements
//! joined by `&&`, such as `device.country in ['de', 'fr'] && percent <= 20`; an element is
//! written either `subject.operator([values])` or `subject operator value`. An element IoF
//! has no equal for makes the whole condition one with no equal, said in words.

use std::collections::BTreeSet;

use crate::convert::model::{Condition, Selects, Test};

/// The element whose list is of devices' installation IDs: here, the devices' IDs.
const DEVICE_IDS: &str = "app.firebaseInstallationId";

/// What a condition selects, when IoF has an equal for all of it.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Shape {
    pub conditions: Vec<Condition>,
    /// The devices its list of installation IDs names.
    pub devices: Option<Vec<String>>,
    /// The share of the devices it takes, from `percent <= N`.
    pub percent: Option<f64>,
}

impl Shape {
    /// Whether it is a share of every device and nothing else.
    pub fn is_share(&self) -> bool {
        self.conditions.is_empty() && self.devices.is_none() && self.percent.is_some()
    }

    /// The devices it selects, but for its share.
    pub fn selects(&self) -> Selects {
        match &self.devices {
            Some(devices) => Selects::Devices(devices.clone()),
            None => Selects::Conditions {
                any: false,
                conditions: self.conditions.clone(),
            },
        }
    }
}

/// What `expression` selects, or why IoF has no equal for it. `firmware` is the element
/// read as `firmware.version`; `shared_seeds` are the seeds other conditions' percentages
/// share.
pub(super) fn shape(
    expression: &str,
    firmware: Option<&str>,
    shared_seeds: &BTreeSet<String>,
) -> Result<Shape, String> {
    let unread = || format!("the expression \"{expression}\", which IoF can't read");
    let tokens = tokens(expression).ok_or_else(unread)?;
    if tokens
        .iter()
        .any(|token| matches!(token.kind, Kind::Symbol("||" | "!")))
    {
        return Err(format!(
            "the expression \"{expression}\", which joins with || or !, where only && is \
             documented"
        ));
    }
    let mut shape = Shape {
        conditions: Vec::new(),
        devices: None,
        percent: None,
    };
    let mut parts = tokens.split(|token| token.kind == Kind::Symbol("&&"));
    let mut elements = 0;
    for part in &mut parts {
        let (Some(first), Some(last)) = (part.first(), part.last()) else {
            return Err(unread());
        };
        let text = &expression[first.start..last.end];
        let element = element(part).ok_or_else(|| format!("the element {text}, which IoF can't read"))?;
        if let Some(condition) = add(&mut shape, &element, text, firmware, shared_seeds)? {
            shape.conditions.push(condition);
        }
        elements += 1;
    }
    if elements == 0 {
        return Err(unread());
    }
    if shape.devices.is_some() && !shape.conditions.is_empty() {
        return Err(format!(
            "the expression \"{expression}\", which joins a list of installation IDs to other \
             elements, which one group can't hold"
        ));
    }
    shape.conditions = ranges(shape.conditions);
    Ok(shape)
}

/// The seeds `percent('seed')` names in `expression`.
pub(super) fn seeds(expression: &str) -> Vec<String> {
    let Some(tokens) = tokens(expression) else {
        return Vec::new();
    };
    tokens
        .windows(3)
        .filter_map(|three| match (&three[0].kind, &three[1].kind, &three[2].kind) {
            (Kind::Word(word), Kind::Symbol("("), Kind::Text(seed)) if word == "percent" => {
                Some(seed.clone())
            }
            _ => None,
        })
        .collect()
}

/// Adds the share or the devices `element`, written `text`, selects to `shape`, and answers
/// the condition it is otherwise, or says why IoF has no equal.
fn add(
    shape: &mut Shape,
    element: &Element,
    text: &str,
    firmware: Option<&str>,
    shared_seeds: &BTreeSet<String>,
) -> Result<Option<Condition>, String> {
    let no_equal = |why: &str| Err(format!("the element {text}{why}"));
    let values = &element.values;
    let op = element.operator.as_str();
    let subject = &element.subject;
    let condition = |field: String, test: Test| Ok(Some(Condition { field, test }));
    let one = || match values.as_slice() {
        [one] => Some(one.clone()),
        _ => None,
    };
    let list = || match values.as_slice() {
        [] => None,
        [one] => Some(Test::Equals(one.clone())),
        _ => Some(Test::In(values.clone())),
    };
    match (subject.name.as_str(), &subject.key, subject.version) {
        ("percent", None, false) => {
            if let Some(seed) = &subject.seed
                && shared_seeds.contains(seed)
            {
                return no_equal(", whose seed other conditions share to split devices together");
            }
            let share = match (op, values.as_slice()) {
                ("<=", [share]) => share.parse::<f64>().ok(),
                ("between", [low, high]) if low.parse::<f64>() == Ok(0.0) => {
                    high.parse::<f64>().ok()
                }
                _ => None,
            };
            match share {
                Some(share) if shape.percent.is_none() && (0.0..=100.0).contains(&share) => {
                    shape.percent = Some(share);
                    Ok(None)
                }
                _ => no_equal(
                    ", a percentage IoF can carry only as percent <= N or between 0 and N, once",
                ),
            }
        }
        (DEVICE_IDS, None, false) if op == "in" && !values.is_empty() && shape.devices.is_none() => {
            shape.devices = Some(values.clone());
            Ok(None)
        }
        (name @ ("app.version" | "app.build"), None, false) => {
            let field = if firmware == Some(name) {
                "firmware.version".to_owned()
            } else {
                name.replace('.', "_")
            };
            match (op, one()) {
                (">=", Some(value)) => condition(field, Test::AtLeast(value)),
                ("<", Some(value)) => condition(field, Test::Below(value)),
                _ => no_equal(", where IoF compares versions by at least (>=) and below (<)"),
            }
        }
        ("app.customSignal", Some(key), true) => match (op, one()) {
            (">=", Some(value)) => condition(key.clone(), Test::AtLeast(value)),
            ("<", Some(value)) => condition(key.clone(), Test::Below(value)),
            _ => no_equal(", where IoF compares versions by at least (>=) and below (<)"),
        },
        ("app.customSignal", Some(key), false) => match (op, one()) {
            ("exactlyMatches", _) => match list() {
                Some(test) => condition(key.clone(), test),
                None => no_equal(", which lists no value"),
            },
            ("==", Some(value)) => condition(key.clone(), Test::Equals(value)),
            ("!=", Some(value)) => condition(key.clone(), Test::NotEquals(value)),
            _ => no_equal(""),
        },
        ("device.os", None, false) | ("app.id", None, false) => {
            let field = subject.name.replace('.', "_");
            match (op, one()) {
                ("==", Some(value)) => condition(field, Test::Equals(value)),
                ("!=", Some(value)) if subject.name == "device.os" => {
                    condition(field, Test::NotEquals(value))
                }
                _ => no_equal(""),
            }
        }
        ("device.country" | "device.language", None, false) if op == "in" => {
            let field = subject.name.replace('.', "_");
            match list() {
                Some(test) => condition(field, test),
                None => no_equal(", which lists no value"),
            }
        }
        _ => no_equal(""),
    }
}

/// The conditions with one at least and one below of the same field joined as a range.
fn ranges(conditions: Vec<Condition>) -> Vec<Condition> {
    let count = |field: &str, below: bool| {
        conditions
            .iter()
            .filter(|condition| condition.field == field)
            .filter(|condition| match condition.test {
                Test::AtLeast(_) => !below,
                Test::Below(_) => below,
                _ => false,
            })
            .count()
    };
    let mut joined: Vec<Condition> = Vec::new();
    for condition in &conditions {
        let field = condition.field.as_str();
        if count(field, false) != 1 || count(field, true) != 1 {
            joined.push(condition.clone());
            continue;
        }
        if joined.iter().any(|done| done.field == field) {
            continue;
        }
        let end = |below: bool| {
            conditions
                .iter()
                .filter(|other| other.field == field)
                .find_map(|other| match (&other.test, below) {
                    (Test::AtLeast(value), false) | (Test::Below(value), true) => {
                        Some(value.clone())
                    }
                    _ => None,
                })
                .expect("counted")
        };
        joined.push(Condition {
            field: field.to_owned(),
            test: Test::Range(end(false), end(true)),
        });
    }
    joined
}

/// One element: what it tests, how, and against what.
#[derive(Debug, PartialEq)]
struct Element {
    subject: Subject,
    /// Such as `==`, `in`, `between` or `exactlyMatches`.
    operator: String,
    /// Its values, lists flattened, numbers as written.
    values: Vec<String>,
}

#[derive(Debug, PartialEq)]
struct Subject {
    /// Such as `app.version`, `app.customSignal` or `percent`.
    name: String,
    /// The key in `app.customSignal['key']`.
    key: Option<String>,
    /// The seed in `percent('seed')`.
    seed: Option<String>,
    /// Compared as a version, as in `version(app.customSignal['key'])`.
    version: bool,
}

/// The element `tokens` write, or `None` when they write none IoF can read.
fn element(tokens: &[Token]) -> Option<Element> {
    let mut at = 0;
    let next = |at: &mut usize| {
        let token = tokens.get(*at).map(|token| &token.kind);
        *at += 1;
        token
    };
    let peek = |at: usize, offset: usize| tokens.get(at + offset).map(|token| &token.kind);
    let expect = |at: &mut usize, symbol: &str| match next(at) {
        Some(Kind::Symbol(found)) if *found == symbol => Some(()),
        _ => None,
    };

    let version = matches!(peek(at, 0), Some(Kind::Word(word)) if word == "version")
        && peek(at, 1) == Some(&Kind::Symbol("("));
    if version {
        at += 2;
    }
    let Some(Kind::Word(first)) = next(&mut at) else {
        return None;
    };
    let mut name = vec![first.clone()];
    while peek(at, 0) == Some(&Kind::Symbol("."))
        && matches!(peek(at, 1), Some(Kind::Word(_)))
        && peek(at, 2) != Some(&Kind::Symbol("("))
    {
        let Some(Kind::Word(word)) = peek(at, 1) else {
            unreachable!()
        };
        name.push(word.clone());
        at += 2;
    }
    let mut key = None;
    if peek(at, 0) == Some(&Kind::Symbol("[")) {
        at += 1;
        let Some(Kind::Text(text)) = next(&mut at) else {
            return None;
        };
        key = Some(text.clone());
        expect(&mut at, "]")?;
    }
    let mut seed = None;
    if name == ["percent"] && peek(at, 0) == Some(&Kind::Symbol("(")) {
        at += 1;
        let Some(Kind::Text(text)) = next(&mut at) else {
            return None;
        };
        seed = Some(text.clone());
        expect(&mut at, ")")?;
    }
    if version {
        expect(&mut at, ")")?;
    }
    let mut values = Vec::new();
    let operator = match next(&mut at)? {
        Kind::Symbol(".") => {
            let operator = match next(&mut at)? {
                Kind::Word(word) => word.clone(),
                Kind::Symbol(symbol @ ("==" | "!=" | ">=" | "<=" | ">" | "<")) => {
                    (*symbol).to_owned()
                }
                _ => return None,
            };
            expect(&mut at, "(")?;
            at = value_list(tokens, at, ")", &mut values)?;
            operator
        }
        Kind::Symbol(symbol @ ("==" | "!=" | ">=" | "<=" | ">" | "<")) => {
            at = value(tokens, at, &mut values)?;
            (*symbol).to_owned()
        }
        Kind::Word(word) if word == "in" => {
            at = value(tokens, at, &mut values)?;
            word.clone()
        }
        Kind::Word(word) if word == "between" => {
            let Some(Kind::Number(low)) = next(&mut at) else {
                return None;
            };
            let Some(Kind::Word(and)) = next(&mut at) else {
                return None;
            };
            let Some(Kind::Number(high)) = next(&mut at) else {
                return None;
            };
            if and != "and" {
                return None;
            }
            values = vec![low.clone(), high.clone()];
            word.clone()
        }
        _ => return None,
    };
    if at != tokens.len() {
        return None;
    }
    Some(Element {
        subject: Subject {
            name: name.join("."),
            key,
            seed,
            version,
        },
        operator,
        values,
    })
}

/// Reads one value at `at` into `values`, a list or a tuple flattened, and answers where
/// it ends.
fn value(tokens: &[Token], at: usize, values: &mut Vec<String>) -> Option<usize> {
    match &tokens.get(at)?.kind {
        Kind::Text(text) | Kind::Number(text) => {
            values.push(text.clone());
            Some(at + 1)
        }
        Kind::Symbol("[") => value_list(tokens, at + 1, "]", values),
        // A function of values, such as dateTime('2026-06-01T00:00:00').
        Kind::Word(_) if tokens.get(at + 1)?.kind == Kind::Symbol("(") => {
            value_list(tokens, at + 2, ")", values)
        }
        Kind::Symbol("(") => value_list(tokens, at + 1, ")", values),
        _ => None,
    }
}

/// Reads values separated by commas up to `close`, and answers where it ends.
fn value_list(
    tokens: &[Token],
    mut at: usize,
    close: &'static str,
    values: &mut Vec<String>) -> Option<usize> {
    if tokens.get(at)?.kind == Kind::Symbol(close) {
        return Some(at + 1);
    }
    loop {
        at = value(tokens, at, values)?;
        match &tokens.get(at)?.kind {
            Kind::Symbol(",") => at += 1,
            Kind::Symbol(symbol) if *symbol == close => return Some(at + 1),
            _ => return None,
        }
    }
}

#[derive(Debug, PartialEq)]
struct Token {
    kind: Kind,
    /// Where it starts and ends in the expression, in bytes.
    start: usize,
    end: usize,
}

#[derive(Debug, Clone, PartialEq)]
enum Kind {
    Word(String),
    /// A quoted string, without its quotes.
    Text(String),
    Number(String),
    Symbol(&'static str),
}

const SYMBOLS: [&str; 15] = [
    "&&", "||", "==", "!=", ">=", "<=", ">", "<", "!", "(", ")", "[", "]", ",", ".",
];

/// The tokens of `expression`, or `None` when it holds one IoF can't read.
fn tokens(expression: &str) -> Option<Vec<Token>> {
    let mut tokens = Vec::new();
    let mut chars = expression.char_indices().peekable();
    while let Some(&(start, c)) = chars.peek() {
        if c.is_whitespace() {
            chars.next();
            continue;
        }
        let kind = if c.is_ascii_alphabetic() || c == '_' {
            let mut word = String::new();
            while let Some(&(_, c)) = chars.peek().filter(|(_, c)| c.is_ascii_alphanumeric() || *c == '_') {
                word.push(c);
                chars.next();
            }
            Kind::Word(word)
        } else if c.is_ascii_digit() || c == '-' {
            let mut number = String::new();
            while let Some(&(_, c)) = chars
                .peek()
                .filter(|(_, c)| c.is_ascii_digit() || *c == '.' || *c == '-')
            {
                number.push(c);
                chars.next();
            }
            Kind::Number(number)
        } else if c == '\'' || c == '"' {
            chars.next();
            let mut text = String::new();
            loop {
                match chars.next()? {
                    (_, '\\') => text.push(chars.next()?.1),
                    (_, end) if end == c => break,
                    (_, other) => text.push(other),
                }
            }
            Kind::Text(text)
        } else {
            let rest = &expression[start..];
            let symbol = SYMBOLS.into_iter().find(|symbol| rest.starts_with(symbol))?;
            for _ in 0..symbol.len() {
                chars.next();
            }
            Kind::Symbol(symbol)
        };
        let end = chars.peek().map_or(expression.len(), |(at, _)| *at);
        tokens.push(Token { kind, start, end });
    }
    Some(tokens)
}
