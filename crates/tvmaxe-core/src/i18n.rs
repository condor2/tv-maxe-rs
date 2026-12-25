//! Interface texts: English in the code, translations in `po/<language>.po`.
//!
//! The English text is also the lookup key. The `.po` files are compiled into
//! the binary (see `build.rs`), so nothing else has to be installed; a text that
//! is not translated yet is shown in English. The language comes from the
//! environment, like for any Unix program: `LANGUAGE`, then `LC_ALL`,
//! `LC_MESSAGES`, `LANG`.
//!
//! ```text
//! tr("Subscriptions")                       // "Abonamente" on a Romanian system
//! fill(tr("Playing: %1"), &[&name])         // %1…%9 replaced in a single pass
//! trn("%n channel", "%n channels", n)       // plural, by the rule in the .po file
//! ```

pub mod po;

use po::Catalog;
use std::fmt::Display;
use std::sync::OnceLock;

include!(concat!(env!("OUT_DIR"), "/catalogs.rs"));

/// The language of the texts in the code.
pub const ENGLISH: &str = "en";

struct Current {
    language: &'static str,
    /// `None` = English.
    catalog: Option<Catalog>,
}

static CURRENT: OnceLock<Current> = OnceLock::new();

/// The language chosen from the process environment (read once).
fn current() -> &'static Current {
    CURRENT.get_or_init(|| load(detect_language(|name| std::env::var(name).ok())))
}

fn load(language: &'static str) -> Current {
    let catalog = catalogs()
        .find(|(code, _)| *code == language)
        // The tests check every file; a broken one would only mean English.
        .and_then(|(_, text)| Catalog::parse(text).ok());
    Current { language, catalog }
}

/// The language in use: `en` or the name of a `.po` file.
pub fn language() -> &'static str {
    current().language
}

/// The languages to choose from: (code, own name), English first. The name is
/// the `X-Language-Name` of the `.po` file, or the code until it is filled in.
pub fn languages() -> Vec<(&'static str, String)> {
    let mut list: Vec<_> = catalogs()
        .map(|(code, text)| {
            let name = po::parse(text)
                .ok()
                .and_then(|entries| po::header_field(&entries, "X-Language-Name"));
            (code, name.unwrap_or_else(|| code.to_owned()))
        })
        .collect();
    list.sort_by(|a, b| a.1.cmp(&b.1));
    list.insert(0, (ENGLISH, "English".to_owned()));
    list
}

/// Fixes the language before the first translation (the integration tests
/// compare texts, so they cannot depend on the system language). Returns
/// `false` if a different language had already been chosen.
#[doc(hidden)]
pub fn force_language(language: &'static str) -> bool {
    CURRENT.get_or_init(|| load(language)).language == language
}

/// The usual Unix order: every entry of `LANGUAGE`, then the effective
/// locale from `LC_ALL`, `LC_MESSAGES` or `LANG`. An explicit preference
/// for English (or `C` / `POSIX`) stops the search.
pub fn detect_language(var: impl Fn(&str) -> Option<String>) -> &'static str {
    let mut candidates: Vec<String> = Vec::new();
    if let Some(list) = var("LANGUAGE") {
        candidates.extend(list.split(':').filter(|s| !s.is_empty()).map(str::to_owned));
    }
    if let Some(locale) = ["LC_ALL", "LC_MESSAGES", "LANG"]
        .iter()
        .filter_map(|name| var(name))
        .find(|v| !v.is_empty())
    {
        candidates.push(locale);
    }
    let available: Vec<&'static str> = catalogs().map(|(code, _)| code).collect();
    candidates
        .iter()
        .find_map(|locale| match_language(locale, &available))
        .unwrap_or(ENGLISH)
}

/// `pt_BR.UTF-8` → `pt_BR` if there is such a translation, otherwise `pt`.
fn match_language(locale: &str, available: &[&'static str]) -> Option<&'static str> {
    let locale = locale.split(['.', '@']).next()?;
    let language = locale.split('_').next()?;
    if ["en", "c", "posix"]
        .iter()
        .any(|l| l.eq_ignore_ascii_case(language))
    {
        return Some(ENGLISH);
    }
    [locale, language].iter().find_map(|wanted| {
        available
            .iter()
            .find(|code| code.eq_ignore_ascii_case(wanted))
            .copied()
    })
}

/// Translates a text. Unknown texts are returned unchanged (in English).
pub fn tr(source: &'static str) -> &'static str {
    current()
        .catalog
        .as_ref()
        .and_then(|c| c.text(source))
        .unwrap_or(source)
}

/// Text with a plural. `one` is also the catalog key; `%n` becomes the number.
pub fn trn(one: &'static str, other: &'static str, n: u64) -> String {
    current()
        .catalog
        .as_ref()
        .and_then(|c| c.plural(one, n))
        .unwrap_or(if n == 1 { one } else { other })
        .replace("%n", &n.to_string())
}

/// Replaces `%1`…`%9` in a single pass: text inserted for one placeholder
/// is not reinterpreted (a channel name containing "%2" stays as it is).
pub fn fill(template: &str, args: &[&dyn Display]) -> String {
    let mut out = String::with_capacity(template.len() + 16);
    let mut chars = template.chars().peekable();
    while let Some(ch) = chars.next() {
        if ch == '%'
            && let Some(d) = chars.peek().and_then(|c| c.to_digit(10))
            && d >= 1
            && (d as usize) <= args.len()
        {
            chars.next();
            out.push_str(&args[d as usize - 1].to_string());
            continue;
        }
        out.push(ch);
    }
    out
}

/// The translations compiled in: (language, content of the `.po` file).
#[doc(hidden)]
pub fn catalogs() -> impl Iterator<Item = (&'static str, &'static str)> {
    CATALOGS.iter().copied()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn env<'a>(pairs: &'a [(&'a str, &'a str)]) -> impl Fn(&str) -> Option<String> + 'a {
        move |name| {
            pairs
                .iter()
                .find(|(k, _)| *k == name)
                .map(|(_, v)| v.to_string())
        }
    }

    #[test]
    fn detects_language_like_gettext() {
        assert_eq!(detect_language(env(&[])), "en");
        assert_eq!(detect_language(env(&[("LANG", "ro_RO.UTF-8")])), "ro");
        assert_eq!(detect_language(env(&[("LANG", "xx_XX.UTF-8")])), "en");
        assert_eq!(
            detect_language(env(&[("LANG", "ro_RO.UTF-8"), ("LC_ALL", "C")])),
            "en",
            "LC_ALL has priority"
        );
        assert_eq!(
            detect_language(env(&[
                ("LANG", "en_US.UTF-8"),
                ("LC_MESSAGES", "ro_RO.UTF-8")
            ])),
            "ro"
        );
        assert_eq!(
            detect_language(env(&[("LANGUAGE", "xx:ro"), ("LANG", "xx_XX.UTF-8")])),
            "ro",
            "second preference in LANGUAGE"
        );
        assert_eq!(
            detect_language(env(&[("LANGUAGE", "en_GB:ro"), ("LANG", "ro_RO.UTF-8")])),
            "en"
        );
    }

    #[test]
    fn matches_the_country_then_the_language() {
        let available = ["pt", "pt_BR", "zh_CN"];
        for (locale, expected) in [
            ("pt_BR.UTF-8", Some("pt_BR")),
            ("pt_PT.UTF-8", Some("pt")),
            ("pt@euro", Some("pt")),
            ("zh_TW", None),
            ("C.UTF-8", Some("en")),
            ("POSIX", Some("en")),
        ] {
            assert_eq!(match_language(locale, &available), expected, "{locale}");
        }
    }

    #[test]
    fn languages_to_choose_from() {
        let list = languages();
        assert_eq!(list[0], ("en", "English".to_owned()));
        assert!(list.contains(&("ro", "Română".to_owned())));
        assert_eq!(list.len(), catalogs().count() + 1);
    }

    #[test]
    fn romanian_plurals() {
        let (_, text) = catalogs().find(|(code, _)| *code == "ro").unwrap();
        let rule = Catalog::parse(text).unwrap().rule;
        let forms: Vec<usize> = [0, 1, 2, 19, 20, 101, 102, 119, 120, 1000]
            .iter()
            .map(|&n| rule.form(n))
            .collect();
        assert_eq!(forms, [1, 0, 1, 1, 2, 1, 1, 1, 2, 2]);
    }

    #[test]
    fn fill_is_single_pass() {
        assert_eq!(fill("%1 · %2", &[&"a %2", &"b"]), "a %2 · b");
        assert_eq!(fill("100% %1", &[&5]), "100% 5");
        assert_eq!(fill("%3 missing", &[&1]), "%3 missing");
    }

    /// Every language: a readable file, the right number of plural forms and
    /// the same placeholders as the English text.
    #[test]
    fn catalogs_are_well_formed() {
        for (code, text) in catalogs() {
            let rule = Catalog::parse(text)
                .unwrap_or_else(|e| panic!("po/{code}.po: {e}"))
                .rule;
            for n in 0..=1000 {
                assert!(rule.form(n) < rule.forms, "po/{code}.po: plural of {n}");
            }
            let mut seen = std::collections::HashSet::new();
            for entry in po::parse(text).unwrap() {
                let id = &entry.id;
                assert!(seen.insert(id.clone()), "po/{code}.po: duplicate {id:?}");
                if id.is_empty() || !entry.is_translated() {
                    continue;
                }
                let forms = entry.plural.as_ref().map_or(1, |_| rule.forms);
                assert_eq!(entry.translations.len(), forms, "po/{code}.po: {id:?}");
                for t in &entry.translations {
                    assert_eq!(
                        placeholders(id),
                        placeholders(t),
                        "po/{code}.po: different placeholders: {id:?}"
                    );
                }
            }
        }
    }

    fn placeholders(s: &str) -> Vec<char> {
        let mut v: Vec<char> = s
            .match_indices('%')
            .filter_map(|(i, _)| s[i + 1..].chars().next())
            .filter(|c| c.is_ascii_digit() || *c == 'n')
            .collect();
        v.sort_unstable();
        v
    }
}
