//! Find files, match patterns, and map matching lines to the functions that contain them.

use std::borrow::Cow;
use std::collections::{BTreeSet, HashMap, HashSet};
use std::fs;
use std::path::{Component, Path, PathBuf};
use std::sync::{Mutex, OnceLock};

use anyhow::{Result, bail};
use encoding_rs::SHIFT_JIS;
use globset::{Glob, GlobMatcher};
use regex::{Regex, RegexBuilder};

use crate::extract::{Function, extract};
use crate::toplevel::unit_for_row;
use crate::lang::{LangSpec, spec_for_path};
use crate::namefilter::{NameFilter, synthesized_words};

const SKIP_DIRS: &[&str] = &[
    ".git", ".hg", ".svn", "node_modules", "__pycache__", ".venv", "venv",
    ".mypy_cache", ".pytest_cache", ".ruff_cache", ".tox", "dist", "build",
    "target", ".next", ".idea", ".vscode", "vendor",
];

pub struct Options {
    pub patterns: Vec<String>,
    pub regex: bool,
    pub word: bool,
    pub ignore_case: Option<bool>, // None = smart case
    pub any_pattern: bool,         // OR instead of AND
    pub name_only: bool,
    pub languages: Vec<String>,
    pub globs: Vec<String>,
    pub max_filesize: u64,
    pub doc: bool, // include comments/attributes directly above functions
    pub top: bool, // also report hits outside functions
    /// Name mode only: skips files whose text cannot contain a matching name.
    pub name_filter: Option<NameFilter>,
}

pub struct Match {
    pub path: PathBuf,
    pub lang: &'static str,
    pub function: Function,
    pub lines: Vec<String>,     // the function's source lines
    pub hit_lines: Vec<usize>,  // 0-based absolute line numbers that matched
    pub name_hit: bool,
    pub score: f64,
}

/// Each pattern as (regex source, case-insensitive), with -E, -w and smart case applied.
pub fn pattern_sources(opts: &Options) -> Vec<(String, bool)> {
    opts.patterns
        .iter()
        .map(|p| {
            let ic = opts.ignore_case.unwrap_or_else(|| *p == p.to_lowercase());
            let mut src = if opts.regex { p.clone() } else { regex::escape(p) };
            if opts.word {
                src = format!(r"\b(?:{src})\b");
            }
            (src, ic)
        })
        .collect()
}

pub fn compile_patterns(opts: &Options) -> Result<Vec<Regex>, regex::Error> {
    pattern_sources(opts)
        .iter()
        .map(|(src, ic)| RegexBuilder::new(src).case_insensitive(*ic).build())
        .collect()
}

// ---------------------------------------------------------------------------
// File discovery
// ---------------------------------------------------------------------------

pub struct GlobFilter {
    includes: Vec<GlobMatcher>,
    excludes: Vec<GlobMatcher>,
}

impl GlobFilter {
    pub fn new(globs: &[String]) -> Result<Self> {
        let mut includes = Vec::new();
        let mut excludes = Vec::new();
        for g in globs {
            // Like fnmatch: `*` also matches `/`.
            let (list, pat) = match g.strip_prefix('!') {
                Some(rest) => (&mut excludes, rest),
                None => (&mut includes, g.as_str()),
            };
            list.push(Glob::new(pat)?.compile_matcher());
        }
        Ok(Self { includes, excludes })
    }

    fn ok(&self, path: &Path) -> bool {
        let name = path.file_name().map(Path::new);
        let hit = |m: &GlobMatcher| m.is_match(path) || name.is_some_and(|n| m.is_match(n));
        if self.excludes.iter().any(hit) {
            return false;
        }
        self.includes.is_empty() || self.includes.iter().any(hit)
    }
}

pub fn list_files(paths: &[String], opts: &Options) -> Result<Vec<PathBuf>> {
    for raw in paths {
        if !Path::new(raw).exists() {
            bail!("{raw}: no such file or directory");
        }
    }
    let globs = GlobFilter::new(&opts.globs)?;
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for raw in paths {
        let p = clean(Path::new(raw));
        let candidates = if p.is_file() {
            vec![p]
        } else {
            walk_dir(&p)
        };
        for f in candidates {
            if !seen.insert(f.clone()) {
                continue;
            }
            let Some(spec) = spec_for_path(&f) else { continue };
            if !opts.languages.is_empty() && !opts.languages.iter().any(|l| l == spec.name) {
                continue;
            }
            if !globs.ok(&f) {
                continue;
            }
            out.push(f);
        }
    }
    Ok(out)
}

/// Files under `root`, sorted by path. Inside a git work tree this honors .gitignore (like
/// `git ls-files --cached --others --exclude-standard`); elsewhere it skips hidden and
/// well-known dependency/build directories.
fn walk_dir(root: &Path) -> Vec<PathBuf> {
    let in_git = in_git_work_tree(root);
    let mut builder = ignore::WalkBuilder::new(root);
    builder
        .hidden(false)
        .ignore(false)
        .parents(true)
        .git_ignore(in_git)
        .git_global(in_git)
        .git_exclude(in_git)
        .filter_entry(move |e| {
            let is_dir = e.file_type().is_some_and(|t| t.is_dir());
            if !is_dir || e.depth() == 0 {
                return true;
            }
            let name = e.file_name().to_string_lossy();
            if in_git {
                name != ".git"
            } else {
                !SKIP_DIRS.contains(&name.as_ref()) && !name.starts_with('.')
            }
        });
    let mut files: Vec<PathBuf> = builder
        .build()
        .filter_map(|e| e.ok())
        .filter(|e| e.depth() > 0 && e.path().is_file())
        .map(|e| clean(e.path()))
        .collect();
    files.sort();
    files
}

fn in_git_work_tree(root: &Path) -> bool {
    let Ok(abs) = fs::canonicalize(root) else { return false };
    abs.ancestors().any(|d| d.join(".git").exists())
}

/// Drop `.` components for nicer output ("./foo.py" -> "foo.py").
fn clean(p: &Path) -> PathBuf {
    let out: PathBuf = p.components().filter(|c| *c != Component::CurDir).collect();
    if out.as_os_str().is_empty() { PathBuf::from(".") } else { out }
}

// ---------------------------------------------------------------------------
// Matching
// ---------------------------------------------------------------------------

/// Decode source text: UTF-8 (BOM stripped), else cp932 / Shift_JIS, else UTF-8 with
/// replacement characters. Valid UTF-8, nearly every file, is borrowed without a copy.
pub fn decode_source(data: &[u8]) -> Cow<'_, str> {
    let data = data.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(data);
    if let Ok(s) = std::str::from_utf8(data) {
        return Cow::Borrowed(s);
    }
    if let Some(s) = SHIFT_JIS.decode_without_bom_handling_and_without_replacement(data) {
        return s;
    }
    String::from_utf8_lossy(data)
}

/// `synthesized_words` per language, computed once.
fn synthesized_words_for(spec: &'static LangSpec) -> &'static str {
    static CACHE: OnceLock<Mutex<HashMap<&'static str, &'static str>>> = OnceLock::new();
    let mut cache = CACHE.get_or_init(Default::default).lock().unwrap();
    cache
        .entry(spec.name)
        .or_insert_with(|| synthesized_words(&(spec.language)()).leak())
}

pub fn search_file(path: &Path, pats: &[Regex], opts: &Options) -> Vec<Match> {
    let Some(spec) = spec_for_path(path) else { return Vec::new() };
    match fs::metadata(path) {
        Ok(m) if m.len() <= opts.max_filesize => {}
        _ => return Vec::new(),
    }
    let Ok(source) = fs::read(path) else { return Vec::new() };
    if source[..source.len().min(8000)].contains(&0) {
        return Vec::new(); // binary
    }

    let combine = |mut it: Box<dyn Iterator<Item = bool> + '_>| {
        if opts.any_pattern { it.any(|b| b) } else { it.all(|b| b) }
    };
    let text = decode_source(&source);
    // Cheap whole-file prefilter before parsing. Not in name mode: anchors like ^ apply
    // to the qualified name there, not to the file.
    if !opts.name_only && !combine(Box::new(pats.iter().map(|p| p.is_match(&text)))) {
        return Vec::new();
    }
    if let Some(filter) = &opts.name_filter
        && !filter.may_match(&text, opts.top.then(|| synthesized_words_for(spec)))
    {
        return Vec::new();
    }

    let str_lines: Vec<String> =
        text.split('\n').map(|l| l.trim_end_matches('\r').to_string()).collect();
    // Parse the decoded text as UTF-8 so names from cp932 files come out right.
    // Decoding keeps every newline, so line numbers are unchanged.
    let Some((tree, functions)) = extract(spec, text.as_bytes(), opts.doc, opts.top) else {
        return Vec::new();
    };
    let top_units = opts.top && !opts.name_only; // name mode searches functions only
    if functions.is_empty() && !top_units {
        return Vec::new();
    }

    if opts.name_only {
        return functions
            .iter()
            .filter(|f| {
                // Match the bare name or the qualified one, so both `^test_` and
                // `Cache\.get` work.
                combine(Box::new(
                    pats.iter().map(|p| p.is_match(&f.name) || p.is_match(&f.qualname)),
                ))
            })
            .map(|f| make_match(path, spec, f.clone(), &str_lines, Vec::new(), true))
            .collect();
    }

    // Per line: which patterns hit it (bitset over pattern indices).
    let hits: Vec<(usize, BTreeSet<usize>)> = str_lines
        .iter()
        .enumerate()
        .filter_map(|(i, ln)| {
            let set: BTreeSet<usize> =
                pats.iter().enumerate().filter(|(_, p)| p.is_match(ln)).map(|(j, _)| j).collect();
            (!set.is_empty()).then_some((i, set))
        })
        .collect();

    let mut candidates: Vec<(Function, Vec<usize>, bool)> = Vec::new();
    for f in functions.iter().cloned() {
        let mut rows = Vec::new();
        let mut found = BTreeSet::new();
        for (r, set) in &hits {
            if f.start_line <= *r && *r <= f.end_line {
                rows.push(*r);
                found.extend(set.iter().copied());
            }
        }
        let name_hit = pats.iter().any(|p| p.is_match(&f.qualname));
        let ok = if opts.any_pattern { !found.is_empty() } else { found.len() == pats.len() };
        if ok {
            candidates.push((f, rows, name_hit));
        }
    }

    // Report each hit in its innermost function: drop an outer function when every one
    // of its hit lines is already shown inside a matching nested function.
    let mut matches = Vec::new();
    for (f, rows, name_hit) in &candidates {
        let inner: Vec<&Function> =
            candidates.iter().map(|(g, _, _)| g).filter(|g| f.contains(g)).collect();
        let own: Vec<usize> = rows
            .iter()
            .copied()
            .filter(|r| !inner.iter().any(|g| g.start_line <= *r && *r <= g.end_line))
            .collect();
        if !inner.is_empty() && own.is_empty() {
            continue;
        }
        matches.push(make_match(path, spec, f.clone(), &str_lines, own, *name_hit));
    }

    if opts.top {
        let src = text.as_bytes();
        matches.extend(top_matches(path, spec, &tree, src, &functions, &hits, &str_lines, pats, opts));
        matches.sort_by_key(|m| (m.function.start_line, std::cmp::Reverse(m.function.end_line)));
    }
    matches
}

/// --top: hits outside every function, grouped by the statement that contains them.
#[allow(clippy::too_many_arguments)]
fn top_matches(
    path: &Path,
    spec: &'static LangSpec,
    tree: &tree_sitter::Tree,
    src: &[u8],
    functions: &[Function],
    hits: &[(usize, BTreeSet<usize>)],
    str_lines: &[String],
    pats: &[Regex],
    opts: &Options,
) -> Vec<Match> {
    // (unit, hit rows, patterns found), in order of first hit; indexed by line span
    let mut groups: Vec<(crate::toplevel::Unit, Vec<usize>, BTreeSet<usize>)> = Vec::new();
    let mut index: HashMap<(usize, usize), usize> = HashMap::new();
    for (r, set) in hits {
        let r = *r;
        if functions.iter().any(|f| f.start_line <= r && r <= f.end_line) {
            continue;
        }
        let line = &str_lines[r];
        let col = line.len() - line.trim_start_matches([' ', '\t']).len();
        let unit = unit_for_row(spec, tree, src, r, col, opts.doc);
        match index.get(&(unit.start_line, unit.end_line)) {
            Some(&i) => {
                groups[i].1.push(r);
                groups[i].2.extend(set.iter().copied());
            }
            None => {
                index.insert((unit.start_line, unit.end_line), groups.len());
                groups.push((unit, vec![r], set.clone()));
            }
        }
    }

    groups
        .into_iter()
        .filter(|(_, _, found)| {
            if opts.any_pattern { !found.is_empty() } else { found.len() == pats.len() }
        })
        .map(|(unit, rows, _)| {
            let name_hit = pats.iter().any(|p| p.is_match(&unit.qualname));
            let f = Function {
                name: unit.name,
                qualname: unit.qualname,
                kind: "toplevel",
                node_type: unit.node_type,
                start_line: unit.start_line,
                end_line: unit.end_line,
            };
            make_match(path, spec, f, str_lines, rows, name_hit)
        })
        .collect()
}

fn make_match(
    path: &Path,
    spec: &'static LangSpec,
    f: Function,
    str_lines: &[String],
    rows: Vec<usize>,
    name_hit: bool,
) -> Match {
    let end = (f.end_line + 1).min(str_lines.len());
    let body: Vec<String> = str_lines[f.start_line.min(end)..end].to_vec();
    let n = body.len().max(1) as f64;
    // Simple relevance: name hits weigh a lot, then hit density.
    let k = rows.len() as f64;
    let score = if name_hit { 10.0 } else { 0.0 } + k + k / n;
    Match {
        path: path.to_path_buf(),
        lang: spec.name,
        function: f,
        lines: body,
        hit_lines: rows,
        name_hit,
        score,
    }
}
