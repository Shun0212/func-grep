//! Name-mode (-n) prefilter: skip parsing files that cannot contain a matching name.
//!
//! Every match of a pattern has to contain one of the literals that regex-syntax can
//! extract from it (`^test_` -> "test_", `get|set` -> "get" or "set"). A function name is
//! built from text of the file, except for what func-grep adds itself: "." between parts
//! of a qualified name, "(" and ")" in callback labels, "!" after a macro name, "…" after
//! a cut, single spaces for collapsed whitespace, and with --top, names like `<comment>`,
//! `<line>` or `<import_statement>` (a grammar node type). So each piece of a literal
//! between those characters must occur in the file, or with --top in those words. A file
//! that fails this test cannot match and is not parsed.

use regex::{Regex, RegexBuilder};
use regex_syntax::hir::literal::{ExtractKind, Extractor, Seq};

/// Above this many literal alternatives per pattern, checking them costs more than
/// parsing; such patterns are not prefiltered.
const MAX_ALTERNATIVES: usize = 32;

pub struct NameFilter {
    any_pattern: bool,
    /// Per pattern: None = no usable literals (every file passes); Some(alternatives) =
    /// the file passes if, for some alternative, every piece occurs in it.
    patterns: Vec<Option<Vec<Vec<Regex>>>>,
}

impl NameFilter {
    /// `sources`: (regex source, case-insensitive) of each pattern, as compiled for
    /// matching. Returns None if no pattern allows any filtering.
    pub fn new(sources: &[(String, bool)], any_pattern: bool) -> Option<Self> {
        let patterns: Vec<_> = sources
            .iter()
            .map(|(src, ic)| alternatives(src, *ic))
            .collect();
        let useful = if any_pattern {
            patterns.iter().all(Option::is_some)
        } else {
            patterns.iter().any(Option::is_some)
        };
        useful.then_some(Self {
            any_pattern,
            patterns,
        })
    }

    /// False only if no function name in `text` can match. `words`: other text names can
    /// be made of (see `synthesized_words`).
    pub fn may_match(&self, text: &str, words: Option<&str>) -> bool {
        let found = |r: &Regex| r.is_match(text) || words.is_some_and(|w| r.is_match(w));
        let check = |p: &Option<Vec<Vec<Regex>>>| match p {
            None => true,
            Some(alts) => alts.iter().any(|pieces| pieces.iter().all(found)),
        };
        if self.any_pattern {
            self.patterns.iter().any(check)
        } else {
            self.patterns.iter().all(check)
        }
    }
}

/// Words that --top names can contain without them being in the file: "line",
/// "comment" and every node type of the language, one per line.
pub fn synthesized_words(language: &tree_sitter::Language) -> String {
    let mut words = vec!["line".to_string(), "comment".to_string()];
    for id in 0..language.node_kind_count() as u16 {
        if let Some(kind) = language.node_kind_for_id(id) {
            words.push(kind.to_string());
        }
    }
    words.join("\n")
}

/// Characters func-grep puts into names itself, plus U+FFFD from a literal cut inside a
/// multi-byte character.
fn is_synthesized(c: char) -> bool {
    matches!(c, '.' | '(' | ')' | '!' | '<' | '>' | '…' | '\u{FFFD}') || c.is_whitespace()
}

fn alternatives(src: &str, ignore_case: bool) -> Option<Vec<Vec<Regex>>> {
    let seq = literals(src)?;
    let lits = seq.literals()?;
    let mut alts = Vec::new();
    for lit in lits {
        let text = String::from_utf8_lossy(lit.as_bytes());
        let mut pieces: Vec<&str> = text
            .split(is_synthesized)
            .filter(|p| !p.is_empty())
            .collect();
        pieces.sort_unstable();
        pieces.dedup();
        if pieces.is_empty() {
            return None; // this alternative requires nothing
        }
        let compiled = pieces
            .iter()
            .map(|p| {
                RegexBuilder::new(&regex::escape(p))
                    .case_insensitive(ignore_case)
                    .build()
            })
            .collect::<Result<Vec<_>, _>>()
            .ok()?;
        alts.push(compiled);
    }
    Some(alts)
}

/// The prefix or suffix literal set with the longest shortest literal, if any is finite
/// and non-empty. An empty set (the pattern can never match) is kept: no file passes.
fn literals(src: &str) -> Option<Seq> {
    // Parsed case-sensitively: with -i the pieces are searched case-insensitively.
    let hir = regex_syntax::Parser::new().parse(src).ok()?;
    let mut best: Option<Seq> = None;
    for kind in [ExtractKind::Prefix, ExtractKind::Suffix] {
        let seq = Extractor::new().kind(kind).extract(&hir);
        let Some(lits) = seq.literals() else { continue };
        if lits.is_empty() {
            return Some(seq);
        }
        if lits.len() > MAX_ALTERNATIVES || seq.min_literal_len() == Some(0) {
            continue;
        }
        let better = match &best {
            None => true,
            Some(b) => seq.min_literal_len() > b.min_literal_len(),
        };
        if better {
            best = Some(seq);
        }
    }
    best
}

#[cfg(test)]
mod tests {
    use super::*;

    impl NameFilter {
        fn may_match_text(&self, text: &str) -> bool {
            self.may_match(text, None)
        }
    }

    fn filter(pattern: &str, ic: bool) -> NameFilter {
        NameFilter::new(&[(pattern.to_string(), ic)], false).expect("filterable")
    }

    #[test]
    fn literal_must_occur() {
        let f = filter("^test_", false);
        assert!(f.may_match_text("def test_x(): pass"));
        assert!(!f.may_match_text("def other(): pass"));
    }

    #[test]
    fn pieces_split_at_synthesized_characters() {
        // "Cache.get" never occurs in the file, but both parts do.
        let f = filter(r"Cache\.get", false);
        assert!(f.may_match_text("class Cache:\n    def get(self): ..."));
        assert!(!f.may_match_text("class Cache:\n    def put(self): ..."));
        // callback label: describe('api').it('fetches')
        let f = filter(r"it\('fetches'\)", false);
        assert!(f.may_match_text("it('fetches', () => {})"));
    }

    #[test]
    fn alternatives_and_case() {
        let f = filter("^(get|set)_", false);
        assert!(f.may_match_text("fn set_x() {}"));
        assert!(!f.may_match_text("fn put_x() {}"));
        let f = filter("cache", true);
        assert!(f.may_match_text("class Cache: pass"));
    }

    #[test]
    fn top_mode_names() {
        let words = synthesized_words(&tree_sitter_python::LANGUAGE.into());
        let f = filter("^<comment>$", false);
        assert!(!f.may_match("x = 1", None));
        assert!(f.may_match("x = 1", Some(&words)));
        let f = filter("import_statement", false);
        assert!(f.may_match("import os", Some(&words)));
        let f = filter("println!", false);
        assert!(f.may_match_text("fn main() { println!(\"hi\"); }"));
    }

    #[test]
    fn unfilterable_patterns() {
        assert!(NameFilter::new(&[(".*".into(), false)], false).is_none());
        assert!(NameFilter::new(&[(r"\w+".into(), false)], false).is_none());
        // with OR, one unfilterable pattern makes the whole filter useless
        assert!(NameFilter::new(&[("foo".into(), false), (".".into(), false)], true).is_none());
    }
}
