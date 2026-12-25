//! Reader for gettext `.po` files: only what the catalogs need (messages,
//! plurals and the `Plural-Forms` rule), so no gettext library is required.

use std::collections::HashMap;

/// One message of a `.po` file.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Entry {
    pub id: String,
    pub plural: Option<String>,
    /// `msgstr`, or `msgstr[0]`, `msgstr[1]`… for a plural.
    pub translations: Vec<String>,
    /// Marked by msgmerge as "check me"; not used, as in gettext.
    pub fuzzy: bool,
}

impl Entry {
    pub fn is_translated(&self) -> bool {
        !self.fuzzy
            && !self.translations.is_empty()
            && self.translations.iter().all(|t| !t.is_empty())
    }
}

/// Reads all the messages, the header (empty `id`) included.
pub fn parse(text: &str) -> Result<Vec<Entry>, String> {
    enum Field {
        None,
        Id,
        Plural,
        Translation,
    }
    let mut entries = Vec::new();
    let mut entry = Entry::default();
    let mut field = Field::None;
    let mut fuzzy = false;

    for (i, line) in text.lines().enumerate() {
        let line = line.trim();
        let error = |what: &str| format!("line {}: {what}: {line}", i + 1);
        if line.is_empty() {
            continue;
        }
        if let Some(comment) = line.strip_prefix('#') {
            if let Some(flags) = comment.strip_prefix(',') {
                fuzzy |= flags.split(',').any(|f| f.trim() == "fuzzy");
            }
            continue;
        }
        let (keyword, literal) = match line.find('"') {
            Some(at) => (line[..at].trim(), &line[at..]),
            None => return Err(error("no text")),
        };
        let value = unquote(literal).ok_or_else(|| error("bad text"))?;
        match keyword {
            "msgid" => {
                if matches!(field, Field::Translation) {
                    entries.push(std::mem::take(&mut entry));
                }
                entry.fuzzy = std::mem::take(&mut fuzzy);
                entry.id = value;
                field = Field::Id;
            }
            "msgid_plural" => {
                entry.plural = Some(value);
                field = Field::Plural;
            }
            // The next text of the message, whatever its number: the test
            // below checks the count, and msgfmt checks the order.
            k if k == "msgstr" || k.starts_with("msgstr[") => {
                entry.translations.push(value);
                field = Field::Translation;
            }
            // A text continued on the next line.
            "" => match field {
                Field::Id => entry.id += &value,
                Field::Plural => *entry.plural.get_or_insert_default() += &value,
                Field::Translation => *entry.translations.last_mut().unwrap() += &value,
                Field::None => return Err(error("text without a keyword")),
            },
            _ => return Err(error("unknown keyword")),
        }
    }
    if matches!(field, Field::Translation) {
        entries.push(entry);
    }
    Ok(entries)
}

/// A field of the header, e.g. `Plural-Forms`; `None` if missing or empty.
pub fn header_field(entries: &[Entry], name: &str) -> Option<String> {
    let header = entries.iter().find(|e| e.id.is_empty())?;
    header.translations.concat().lines().find_map(|line| {
        let value = line.strip_prefix(name)?.strip_prefix(':')?.trim();
        (!value.is_empty()).then(|| value.to_owned())
    })
}

fn unquote(literal: &str) -> Option<String> {
    let inner = literal.strip_prefix('"')?.strip_suffix('"')?;
    let mut out = String::with_capacity(inner.len());
    let mut chars = inner.chars();
    while let Some(c) = chars.next() {
        out.push(match c {
            '\\' => match chars.next()? {
                'n' => '\n',
                't' => '\t',
                c @ ('"' | '\\') => c,
                _ => return None,
            },
            '"' => return None,
            c => c,
        });
    }
    Some(out)
}

/// The translations of one language, ready for lookup.
#[derive(Debug)]
pub struct Catalog {
    texts: HashMap<String, String>,
    plurals: HashMap<String, Vec<String>>,
    pub rule: PluralRule,
}

impl Catalog {
    pub fn parse(text: &str) -> Result<Self, String> {
        let mut catalog = Self {
            texts: HashMap::new(),
            plurals: HashMap::new(),
            rule: PluralRule::parse("nplurals=2; plural=n != 1;")?,
        };
        let entries = parse(text)?;
        if let Some(rule) = header_field(&entries, "Plural-Forms") {
            catalog.rule = PluralRule::parse(&rule)?;
        }
        for mut entry in entries {
            if entry.id.is_empty() || !entry.is_translated() {
                // The header, or a text shown in English.
            } else if entry.plural.is_some() {
                catalog.plurals.insert(entry.id, entry.translations);
            } else {
                catalog.texts.insert(entry.id, entry.translations.remove(0));
            }
        }
        Ok(catalog)
    }

    pub fn text(&self, id: &str) -> Option<&str> {
        self.texts.get(id).map(String::as_str)
    }

    pub fn plural(&self, id: &str, n: u64) -> Option<&str> {
        let forms = self.plurals.get(id)?;
        forms.get(self.rule.form(n)).map(String::as_str)
    }
}

/// `Plural-Forms`: how many forms a language has and which one a number takes,
/// as a C expression of `n`.
#[derive(Debug)]
pub struct PluralRule {
    pub forms: usize,
    expr: Expr,
}

#[derive(Debug)]
enum Expr {
    N,
    Number(u64),
    Not(Box<Expr>),
    Binary(&'static str, Box<Expr>, Box<Expr>),
    If(Box<Expr>, Box<Expr>, Box<Expr>),
}

/// Binary operators, from the loosest to the tightest. Within a level, the
/// longer operator comes first (`<=` before `<`).
const OPERATORS: &[&[&str]] = &[
    &["||"],
    &["&&"],
    &["==", "!="],
    &["<=", ">=", "<", ">"],
    &["+", "-"],
    &["*", "/", "%"],
];

impl PluralRule {
    /// Parses `nplurals=2; plural=n != 1;`.
    pub fn parse(rule: &str) -> Result<Self, String> {
        let error = || format!("bad Plural-Forms: {}", rule.trim());
        let field = |name: &str| {
            rule.split(';')
                .find_map(|part| part.trim().strip_prefix(name)?.trim().strip_prefix('='))
        };
        let forms = field("nplurals")
            .and_then(|v| v.trim().parse().ok())
            .filter(|n| *n > 0)
            .ok_or_else(error)?;
        let mut rest = field("plural").ok_or_else(error)?;
        let expr = Expr::parse(&mut rest)
            .filter(|_| rest.trim().is_empty())
            .ok_or_else(error)?;
        Ok(Self { forms, expr })
    }

    pub fn form(&self, n: u64) -> usize {
        self.expr.eval(n) as usize
    }
}

impl Expr {
    fn parse(s: &mut &str) -> Option<Self> {
        let condition = Self::binary(s, 0)?;
        if !eat(s, "?") {
            return Some(condition);
        }
        let yes = Self::parse(s)?;
        if !eat(s, ":") {
            return None;
        }
        let no = Self::parse(s)?;
        Some(Self::If(condition.into(), yes.into(), no.into()))
    }

    fn binary(s: &mut &str, level: usize) -> Option<Self> {
        let Some(operators) = OPERATORS.get(level) else {
            return Self::operand(s);
        };
        let mut left = Self::binary(s, level + 1)?;
        while let Some(op) = operators.iter().find(|op| eat(s, op)) {
            let right = Self::binary(s, level + 1)?;
            left = Self::Binary(op, left.into(), right.into());
        }
        Some(left)
    }

    fn operand(s: &mut &str) -> Option<Self> {
        if eat(s, "n") {
            return Some(Self::N);
        }
        if eat(s, "!") {
            return Some(Self::Not(Self::operand(s)?.into()));
        }
        if eat(s, "(") {
            let inner = Self::parse(s)?;
            return eat(s, ")").then_some(inner);
        }
        let digits = s.len() - s.trim_start_matches(|c: char| c.is_ascii_digit()).len();
        let (number, rest) = s.split_at(digits);
        *s = rest;
        number.parse().ok().map(Self::Number)
    }

    fn eval(&self, n: u64) -> u64 {
        match self {
            Self::N => n,
            Self::Number(value) => *value,
            Self::Not(e) => u64::from(e.eval(n) == 0),
            Self::If(condition, yes, no) => {
                if condition.eval(n) != 0 {
                    yes.eval(n)
                } else {
                    no.eval(n)
                }
            }
            Self::Binary(op, a, b) => {
                let (a, b) = (a.eval(n), b.eval(n));
                match *op {
                    "||" => u64::from(a != 0 || b != 0),
                    "&&" => u64::from(a != 0 && b != 0),
                    "==" => u64::from(a == b),
                    "!=" => u64::from(a != b),
                    "<=" => u64::from(a <= b),
                    ">=" => u64::from(a >= b),
                    "<" => u64::from(a < b),
                    ">" => u64::from(a > b),
                    "+" => a.wrapping_add(b),
                    "-" => a.wrapping_sub(b),
                    "*" => a.wrapping_mul(b),
                    "/" => a.checked_div(b).unwrap_or(0),
                    _ => a.checked_rem(b).unwrap_or(0),
                }
            }
        }
    }
}

/// Skips spaces, then `token` if it comes next.
fn eat(s: &mut &str, token: &str) -> bool {
    *s = s.trim_start();
    match s.strip_prefix(token) {
        Some(rest) => {
            *s = rest;
            true
        }
        None => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = r#"
# A comment.
msgid ""
msgstr ""
"Language: xx\n"
"Plural-Forms: nplurals=2; plural=n > 1;\n"

#: src/a.rs
msgid "Stop"
msgstr "Halt"

msgid ""
"Two "
"lines\n"
msgstr ""
"Zwei \"Zeilen\"\n"

#, fuzzy, c-format
msgid "Unsure"
msgstr "Unsicher"

msgid "Missing"
msgstr ""

msgid "%n file"
msgid_plural "%n files"
msgstr[0] "%n Datei"
msgstr[1] "%n Dateien"

#~ msgid "Old"
#~ msgstr "Alt"
"#;

    #[test]
    fn reads_a_catalog() {
        let c = Catalog::parse(SAMPLE).unwrap();
        assert_eq!(c.text("Stop"), Some("Halt"));
        assert_eq!(c.text("Two lines\n"), Some("Zwei \"Zeilen\"\n"));
        assert_eq!(c.text("Unsure"), None, "fuzzy");
        assert_eq!(c.text("Missing"), None, "not translated yet");
        assert_eq!(c.text("Old"), None, "obsolete");
        assert_eq!(c.text(""), None, "the header");
        assert_eq!(c.plural("%n file", 0), Some("%n Datei"), "rule of the file");
        assert_eq!(c.plural("%n file", 2), Some("%n Dateien"));
    }

    #[test]
    fn header_fields() {
        let entries = parse(SAMPLE).unwrap();
        assert_eq!(header_field(&entries, "Language").as_deref(), Some("xx"));
        assert_eq!(header_field(&entries, "Lang"), None);
        let empty = parse("msgid \"\"\nmsgstr \"X-Language-Name: \\n\"").unwrap();
        assert_eq!(header_field(&empty, "X-Language-Name"), None);
    }

    #[test]
    fn mistakes_are_reported_with_the_line() {
        for bad in [
            "msgid \"a",
            "msgid a",
            "\"a\"",
            "msgtxt \"a\"",
            "msgid \"\\q\"",
        ] {
            let e = parse(&format!("\n{bad}\n")).unwrap_err();
            assert!(e.starts_with("line 2:"), "{bad}: {e}");
        }
    }

    fn forms(rule: &str, numbers: &[u64]) -> Vec<usize> {
        let rule = PluralRule::parse(rule).unwrap();
        numbers.iter().map(|&n| rule.form(n)).collect()
    }

    #[test]
    fn plural_rules() {
        assert_eq!(forms("nplurals=1; plural=0;", &[0, 1, 5]), [0, 0, 0]);
        assert_eq!(forms("nplurals=2; plural=(n != 1);", &[0, 1, 2]), [1, 0, 1]);
        let polish = "nplurals=3; plural=(n==1 ? 0 : n%10>=2 && n%10<=4 && \
                      (n%100<10 || n%100>=20) ? 1 : 2);";
        assert_eq!(
            forms(polish, &[1, 2, 5, 12, 22, 25, 112]),
            [0, 1, 2, 2, 1, 2, 2]
        );
        for bad in [
            "",
            "nplurals=2;",
            "nplurals=2; plural=n !;",
            "nplurals=0; plural=0;",
        ] {
            assert!(PluralRule::parse(bad).is_err(), "{bad:?}");
        }
    }
}
