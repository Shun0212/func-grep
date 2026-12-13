//! func-grep: search code and get back the whole functions that match.

mod extract;
mod lang;
mod namefilter;
mod search;
mod toplevel;

use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::io::{self, BufWriter, IsTerminal, Write};
use std::process::ExitCode;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::thread;

use clap::{ArgGroup, Parser, ValueEnum};
use rayon::prelude::*;
use regex::Regex;

use namefilter::NameFilter;
use search::{Match, Options, compile_patterns, list_files, pattern_sources, search_file};

const LANG_NAMES: &str = "python, javascript, typescript, tsx, go, rust, java, c, cpp, ruby";

#[derive(Clone, Copy, ValueEnum)]
enum ColorChoice {
    Auto,
    Always,
    Never,
}

#[derive(Parser)]
#[command(
    name = "func-grep",
    version,
    about = "Search code and get back the whole functions that match.",
    after_help = "examples:
  func-grep token                 functions that mention 'token'
  func-grep -e cache -e expire    functions that mention both
  func-grep -E 'retr(y|ies)' src  regex, only under src/
  func-grep -n '^test_'  -E       match function names only
  func-grep -l open -t python     list matching functions only",
    group(ArgGroup::new("case").args(["ignore_case", "case_sensitive"]))
)]
struct Cli {
    /// Text to search for (literal unless -E)
    pattern: Option<String>,
    /// Files or directories (default: .)
    paths: Vec<String>,
    /// Additional pattern; a function must match all of them (see --any)
    #[arg(short = 'e', long = "pattern", value_name = "PATTERN")]
    extra: Vec<String>,
    /// A function matching any pattern is enough (OR instead of AND)
    #[arg(long)]
    any: bool,
    /// Patterns are regular expressions
    #[arg(short = 'E', long)]
    regex: bool,
    /// Match whole words only
    #[arg(short, long)]
    word: bool,
    /// Case-insensitive
    #[arg(short, long)]
    ignore_case: bool,
    /// Case-sensitive (default: smart case, insensitive if all lowercase)
    #[arg(short = 's', long)]
    case_sensitive: bool,
    /// Match against function names (Class.method) instead of bodies
    #[arg(short, long)]
    name: bool,
    /// Include the comments and attributes directly above each function
    #[arg(short, long)]
    doc: bool,
    /// Also report hits outside functions, as the statement or member that contains them (class attributes, constants, imports, ...)
    #[arg(short = 'T', long)]
    top: bool,
    /// Only these languages: python, javascript, typescript, tsx, go, rust, java, c, cpp, ruby
    #[arg(short = 't', long = "type", value_name = "LANG")]
    types: Vec<String>,
    /// Include files matching glob; prefix with ! to exclude
    #[arg(short = 'g', long = "glob")]
    globs: Vec<String>,
    /// Print only location and name of each matching function
    #[arg(short, long, help_heading = "Output")]
    list: bool,
    /// Print only matching lines with N lines of context, not whole functions
    #[arg(short = 'C', long, value_name = "N", help_heading = "Output")]
    context: Option<usize>,
    /// Truncate each printed function after N lines (0 = no limit)
    #[arg(long, value_name = "N", default_value_t = 0, help_heading = "Output")]
    max_lines: usize,
    /// Stop after N functions
    #[arg(short = 'm', long, value_name = "N", default_value_t = 0, help_heading = "Output")]
    max_count: usize,
    /// Sort by relevance (name hits, number of hits) instead of file order
    #[arg(long, help_heading = "Output")]
    rank: bool,
    /// JSON Lines output, one function per line
    #[arg(long, help_heading = "Output")]
    json: bool,
    #[arg(long, value_enum, default_value_t = ColorChoice::Auto, help_heading = "Output")]
    color: ColorChoice,
    /// Worker threads (default: auto; 1 disables parallelism)
    #[arg(short = 'j', long, value_name = "N", default_value_t = 0)]
    jobs: usize,
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    match run(cli) {
        Ok(code) => ExitCode::from(code),
        Err(e) => {
            if let Some(io) = e.downcast_ref::<io::Error>()
                && io.kind() == io::ErrorKind::BrokenPipe {
                    return ExitCode::SUCCESS; // e.g. piped into `head`
                }
            eprintln!("func-grep: {e}");
            ExitCode::from(2)
        }
    }
}

fn usage_error(msg: &str) -> ! {
    use clap::CommandFactory;
    Cli::command().error(clap::error::ErrorKind::ValueValidation, msg).exit()
}

fn run(cli: Cli) -> anyhow::Result<u8> {
    let mut patterns: Vec<String> = cli.pattern.iter().cloned().chain(cli.extra.clone()).collect();
    let mut paths = cli.paths.clone();
    if !cli.extra.is_empty()
        && let Some(p) = &cli.pattern {
            // With -e, the positional is a path, like grep.
            patterns = cli.extra.clone();
            paths.insert(0, p.clone());
        }
    if patterns.is_empty() {
        usage_error("no pattern given");
    }
    if patterns.iter().any(|p| p.is_empty()) {
        usage_error("empty pattern");
    }
    let unknown: Vec<&str> =
        cli.types.iter().filter(|t| lang::by_name(t).is_none()).map(|s| s.as_str()).collect();
    if !unknown.is_empty() {
        usage_error(&format!(
            "unknown language(s): {} (choose from {LANG_NAMES})",
            unknown.join(", ")
        ));
    }
    if paths.is_empty() {
        paths.push(".".into());
    }

    let mut opts = Options {
        patterns,
        regex: cli.regex,
        word: cli.word,
        ignore_case: if cli.ignore_case {
            Some(true)
        } else if cli.case_sensitive {
            Some(false)
        } else {
            None
        },
        any_pattern: cli.any,
        name_only: cli.name,
        languages: cli.types.clone(),
        globs: cli.globs.clone(),
        max_filesize: 2_000_000,
        doc: cli.doc,
        top: cli.top,
        name_filter: None,
    };
    let pats = match compile_patterns(&opts) {
        Ok(p) => p,
        Err(e) => {
            eprintln!("func-grep: bad regex: {e}");
            return Ok(2);
        }
    };
    if opts.name_only {
        opts.name_filter = NameFilter::new(&pattern_sources(&opts), opts.any_pattern);
    }

    let color = match cli.color {
        ColorChoice::Always => true,
        ColorChoice::Never => false,
        ColorChoice::Auto => {
            io::stdout().is_terminal() && std::env::var_os("NO_COLOR").is_none()
        }
    };
    let style = Style { enabled: color && !cli.json };

    let files = list_files(&paths, &opts)?;
    if cli.jobs > 0 {
        // Ignore the error if a pool already exists.
        let _ = rayon::ThreadPoolBuilder::new().num_threads(cli.jobs).build_global();
    }

    let stdout = io::stdout();
    // Show results as they are found on a terminal; batch writes when piped.
    let interactive = stdout.is_terminal();
    let mut out = BufWriter::new(stdout.lock());
    let mut count = 0usize;
    let mut emit = |m: &Match, out: &mut BufWriter<_>| -> io::Result<bool> {
        if cli.json {
            writeln!(out, "{}", to_json(m))?;
        } else if cli.list {
            writeln!(out, "{}", header(m, &style))?;
        } else {
            if count > 0 {
                writeln!(out)?;
            }
            writeln!(out, "{}", header(m, &style))?;
            print_body(out, m, &pats, &style, cli.context, cli.max_lines)?;
        }
        count += 1;
        if interactive {
            out.flush()?;
        }
        Ok(cli.max_count > 0 && count >= cli.max_count)
    };

    if cli.rank {
        let mut all: Vec<Match> = files
            .par_iter()
            .flat_map_iter(|f| search_file(f, &pats, &opts))
            .collect();
        // Stable: ties keep file order.
        all.sort_by(|a, b| b.score.total_cmp(&a.score));
        for m in &all {
            if emit(m, &mut out)? {
                break;
            }
        }
    } else {
        // Workers search all files in parallel and send (file index, matches); this
        // thread prints them in file order as soon as each next file is done. No
        // per-batch barrier, so one slow file never stalls the others.
        let stop = AtomicBool::new(false);
        let (tx, rx) = mpsc::channel::<(usize, Vec<Match>)>();
        thread::scope(|scope| -> io::Result<()> {
            let (files, pats, opts, stop) = (&files, &pats, &opts, &stop);
            scope.spawn(move || {
                files.par_iter().enumerate().for_each_with(tx, |tx, (i, f)| {
                    if stop.load(Ordering::Relaxed) {
                        return;
                    }
                    let found = search_file(f, pats, opts);
                    if tx.send((i, found)).is_err() {
                        stop.store(true, Ordering::Relaxed);
                    }
                });
            });
            let result = (|| {
                let mut pending: BTreeMap<usize, Vec<Match>> = BTreeMap::new();
                let mut next = 0;
                for (i, found) in &rx {
                    pending.insert(i, found);
                    while let Some(found) = pending.remove(&next) {
                        next += 1;
                        for m in &found {
                            if emit(m, &mut out)? {
                                return Ok(());
                            }
                        }
                    }
                }
                Ok(())
            })();
            // Early exit (-m, closed pipe): tell the workers to stop.
            stop.store(true, Ordering::Relaxed);
            drop(rx);
            result
        })?;
    }
    out.flush()?;
    Ok(if count > 0 { 0 } else { 1 })
}

// ---------------------------------------------------------------------------
// Output
// ---------------------------------------------------------------------------

struct Style {
    enabled: bool,
}

impl Style {
    fn wrap(&self, code: &str, s: &str) -> String {
        if self.enabled { format!("\x1b[{code}m{s}\x1b[0m") } else { s.to_string() }
    }
    fn path(&self, s: &str) -> String { self.wrap("35", s) }
    fn lineno(&self, s: &str) -> String { self.wrap("32", s) }
    fn name(&self, s: &str) -> String { self.wrap("1;33", s) }
    fn dim(&self, s: &str) -> String { self.wrap("2", s) }
    fn hit(&self, s: &str) -> String { self.wrap("1;31", s) }
}

/// Paths always use `/`, on Windows too, so output is the same on every system.
fn display_path(m: &Match) -> String {
    let s = m.path.to_string_lossy();
    if cfg!(windows) { s.replace('\\', "/") } else { s.into_owned() }
}

fn header(m: &Match, style: &Style) -> String {
    let f = &m.function;
    let loc = format!("{}:{}-{}", display_path(m), f.start_line + 1, f.end_line + 1);
    let mut info = format!("{} {}", m.lang, f.kind);
    if !m.hit_lines.is_empty() {
        let n = m.hit_lines.len();
        info += &format!(", {n} hit{}", if n != 1 { "s" } else { "" });
    }
    format!("{}  {}  {}", style.path(&loc), style.name(&f.qualname), style.dim(&format!("({info})")))
}

fn print_body(
    out: &mut impl Write,
    m: &Match,
    pats: &[Regex],
    style: &Style,
    context: Option<usize>,
    max_lines: usize,
) -> io::Result<()> {
    let start = m.function.start_line;
    let width = (m.function.end_line + 1).to_string().len();
    let hit_set: HashSet<usize> = m.hit_lines.iter().copied().collect();

    let rows: Vec<usize> = match context {
        Some(c) if !m.hit_lines.is_empty() => {
            let mut keep = BTreeSet::from([0usize]); // always show the signature line
            for &r in &m.hit_lines {
                let rel = (r - start) as isize;
                for k in (rel - c as isize)..=(rel + c as isize) {
                    if k >= 0 && (k as usize) < m.lines.len() {
                        keep.insert(k as usize);
                    }
                }
            }
            keep.into_iter().collect()
        }
        _ => (0..m.lines.len()).collect(),
    };

    let mut prev: Option<usize> = None;
    for (shown, &k) in rows.iter().enumerate() {
        if max_lines > 0 && shown >= max_lines {
            let msg = format!("{:>width$} ┆ … ({} more lines)", "", rows.len() - shown);
            writeln!(out, "{}", style.dim(&msg))?;
            break;
        }
        if prev.is_some_and(|p| k != p + 1) {
            writeln!(out, "{}", style.dim(&format!("{:>width$} ┆", "")))?;
        }
        let abs_row = start + k;
        let num = format!("{:>width$}", abs_row + 1);
        let (num, line) = if hit_set.contains(&abs_row) {
            (style.lineno(&num), highlight(&m.lines[k], pats, style))
        } else {
            (style.dim(&num), m.lines[k].clone())
        };
        writeln!(out, "{num} {} {line}", style.dim("│"))?;
        prev = Some(k);
    }
    Ok(())
}

fn highlight(line: &str, pats: &[Regex], style: &Style) -> String {
    if !style.enabled {
        return line.to_string();
    }
    let mut spans: Vec<(usize, usize)> = pats
        .iter()
        .flat_map(|p| p.find_iter(line).map(|m| (m.start(), m.end())))
        .filter(|(s, e)| e > s)
        .collect();
    spans.sort();
    let mut out = String::new();
    let mut pos = 0;
    for (s, e) in spans {
        let s = s.max(pos);
        if s >= e {
            continue;
        }
        out.push_str(&line[pos..s]);
        out.push_str(&style.hit(&line[s..e]));
        pos = e;
    }
    out.push_str(&line[pos..]);
    out
}

/// One JSON object per line: `"key": value` pairs separated by `, `, non-ASCII text as is.
fn to_json(m: &Match) -> String {
    let f = &m.function;
    let s = |v: &str| serde_json::to_string(v).unwrap();
    let hit_lines: Vec<String> = m.hit_lines.iter().map(|r| (r + 1).to_string()).collect();
    // Round on the exact decimal value (ties to even). Multiplying by 1000 first would
    // add float error (9.1125 -> 9.113 instead of 9.112).
    let score: f64 = format!("{:.3}", m.score).parse().unwrap();
    let fields: [(&str, String); 12] = [
        ("path", s(&display_path(m))),
        ("language", s(m.lang)),
        ("name", s(&f.name)),
        ("qualname", s(&f.qualname)),
        ("kind", s(f.kind)),
        ("node_type", s(&f.node_type)),
        ("start_line", (f.start_line + 1).to_string()),
        ("end_line", (f.end_line + 1).to_string()),
        ("hit_lines", format!("[{}]", hit_lines.join(", "))),
        ("name_hit", m.name_hit.to_string()),
        ("score", serde_json::to_string(&score).unwrap()),
        ("code", s(&m.lines.join("\n"))),
    ];
    let body: Vec<String> = fields.iter().map(|(k, v)| format!("\"{k}\": {v}")).collect();
    format!("{{{}}}", body.join(", "))
}
