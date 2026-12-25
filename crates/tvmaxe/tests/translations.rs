//! Translation coverage: `po/tvmaxe.pot` lists every `tr("…")` / `trn("…", …)`
//! of the code, no `.po` file keeps texts that no longer exist, and the Romanian
//! translation is complete (other languages may be partial: what is missing is
//! shown in English).
//!
//! After changing texts in the code:
//!
//! ```sh
//! scripts/update-translations.sh
//! ```

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use tvmaxe_core::i18n::{catalogs, po};

fn sources() -> Vec<PathBuf> {
    let crates = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    let mut files = Vec::new();
    let mut dirs = vec![crates.join("tvmaxe/src"), crates.join("tvmaxe-core/src")];
    while let Some(dir) = dirs.pop() {
        for entry in std::fs::read_dir(&dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                dirs.push(path);
            } else if path.extension().is_some_and(|e| e == "rs")
                && !path.ends_with("tvmaxe-core/src/i18n.rs")
                && !path.ends_with("tvmaxe-core/src/i18n/po.rs")
            {
                files.push(path);
            }
        }
    }
    files.sort();
    files
}

/// A Rust string literal starting at `s[0] == '"'`: (content, length).
/// Handles the escapes used in the code and line continuations (`\` + newline).
fn string_literal(s: &str) -> Option<(String, usize)> {
    let mut out = String::new();
    let mut chars = s.char_indices().skip(1).peekable();
    while let Some((i, c)) = chars.next() {
        match c {
            '"' => return Some((out, i + 1)),
            '\\' => match chars.next()?.1 {
                'n' => out.push('\n'),
                't' => out.push('\t'),
                '"' => out.push('"'),
                '\\' => out.push('\\'),
                '\'' => out.push('\''),
                '\n' => {
                    while chars.peek().is_some_and(|(_, c)| c.is_whitespace()) {
                        chars.next();
                    }
                }
                other => panic!("unexpected escape \\{other}"),
            },
            c => out.push(c),
        }
    }
    None
}

/// The string literals after `name(` (or `name!(`), separated by commas.
fn literal_args(code: &str, at: usize, count: usize) -> Option<Vec<String>> {
    let mut rest = &code[at..];
    let mut args = Vec::new();
    while args.len() < count {
        rest = rest.trim_start_matches(|c: char| c.is_whitespace() || c == ',');
        let (lit, len) = string_literal(rest).filter(|_| rest.starts_with('"'))?;
        args.push(lit);
        rest = &rest[len..];
    }
    Some(args)
}

/// A text of the code: its plural, if any, and the files that use it.
#[derive(Default)]
struct Text {
    plural: Option<String>,
    files: BTreeSet<String>,
}

struct Usage {
    texts: BTreeMap<String, Text>,
    dynamic: Vec<String>,
}

fn root() -> &'static Path {
    let crates = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    crates.parent().unwrap()
}

fn collect() -> Usage {
    let mut u = Usage {
        texts: BTreeMap::new(),
        dynamic: Vec::new(),
    };
    for file in sources() {
        let code = std::fs::read_to_string(&file).unwrap();
        let name = file.strip_prefix(root()).unwrap().display().to_string();
        for (pat, count) in [("tr(", 1), ("trn(", 2)] {
            for (i, _) in code.match_indices(pat) {
                let line_start = code[..i].rfind('\n').map_or(0, |n| n + 1);
                if code[line_start..i].trim_start().starts_with("//") {
                    continue; // comentariu
                }
                let prev = code[..i].chars().next_back().unwrap_or(' ');
                if prev.is_alphanumeric() || prev == '_' || prev == '.' {
                    continue; // another identifier, e.g. `str(` or `.tr(`
                }
                let start = i + pat.len();
                if let Some(mut args) = literal_args(&code, start, count) {
                    let plural = (count == 2).then(|| args.remove(1));
                    let text = u.texts.entry(args.remove(0)).or_default();
                    text.plural = text.plural.take().or(plural);
                    text.files.insert(name.clone());
                } else {
                    let line = code[..i].lines().count();
                    let snippet: String = code[start..].chars().take(30).collect();
                    u.dynamic.push(format!("{name}:{line}: {pat}{snippet}"));
                }
            }
        }
    }
    assert!(
        u.texts.len() > 100,
        "the scan did not find the texts ({})",
        u.texts.len()
    );
    u
}

/// The template for translators, in the format of xgettext.
fn template(u: &Usage) -> String {
    let quote = |s: &str| {
        let s = s.replace('\\', "\\\\").replace('"', "\\\"");
        format!("\"{}\"", s.replace('\n', "\\n").replace('\t', "\\t"))
    };
    let mut out = String::from(
        r#"# Texts of TV-Maxe, extracted from the code by scripts/update-translations.sh.
# This file is distributed under the same license as TV-Maxe.
#
# %1, %2… and %n are replaced with values: keep them in the translation.
# X-Language-Name is the name shown in Preferences, in the language itself
# (Română, Deutsch, Français…).
#, fuzzy
msgid ""
msgstr ""
"Project-Id-Version: tvmaxe\n"
"Language: \n"
"MIME-Version: 1.0\n"
"Content-Type: text/plain; charset=UTF-8\n"
"Content-Transfer-Encoding: 8bit\n"
"Plural-Forms: nplurals=INTEGER; plural=EXPRESSION;\n"
"X-Language-Name: \n"
"#,
    );
    for (id, text) in &u.texts {
        out.push('\n');
        for file in &text.files {
            out += &format!("#: {file}\n");
        }
        out += &format!("msgid {}\n", quote(id));
        match &text.plural {
            Some(plural) => {
                out += &format!("msgid_plural {}\n", quote(plural));
                out += "msgstr[0] \"\"\nmsgstr[1] \"\"\n";
            }
            None => out += "msgstr \"\"\n",
        }
    }
    out
}

/// With `TVMAXE_UPDATE_POT=1` the template is written instead of checked.
#[test]
fn template_is_up_to_date() {
    let path = root().join("po/tvmaxe.pot");
    let expected = template(&collect());
    if std::env::var_os("TVMAXE_UPDATE_POT").is_some() {
        std::fs::write(&path, expected).unwrap();
        return;
    }
    let found = std::fs::read_to_string(&path).unwrap_or_default();
    assert!(
        found == expected,
        "po/tvmaxe.pot does not match the texts in the code; run scripts/update-translations.sh"
    );
}

#[test]
fn romanian_is_complete() {
    let (_, text) = catalogs().find(|(code, _)| *code == "ro").unwrap();
    let translated: BTreeMap<String, Option<String>> = po::parse(text)
        .unwrap()
        .into_iter()
        .filter(po::Entry::is_translated)
        .map(|entry| (entry.id, entry.plural))
        .collect();
    let u = collect();
    let missing: Vec<&String> = u
        .texts
        .iter()
        .filter(|(id, text)| translated.get(*id) != Some(&text.plural))
        .map(|(id, _)| id)
        .collect();
    assert!(missing.is_empty(), "no Romanian translation: {missing:#?}");
}

#[test]
fn translations_have_no_unused_texts() {
    let u = collect();
    for (code, text) in catalogs() {
        let unused: Vec<String> = po::parse(text)
            .unwrap()
            .into_iter()
            .map(|entry| entry.id)
            .filter(|id| !id.is_empty() && !u.texts.contains_key(id))
            .collect();
        assert!(
            unused.is_empty(),
            "po/{code}.po: texts no longer used in the code: {unused:#?}"
        );
    }
}

#[test]
fn all_calls_use_literals() {
    // A `tr(variable)` cannot be checked by the tests above.
    let u = collect();
    assert!(
        u.dynamic.is_empty(),
        "tr() calls with a non-literal argument: {:#?}",
        u.dynamic
    );
}
