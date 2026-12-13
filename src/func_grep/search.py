"""Find files, match patterns, and map matching lines to the functions that contain them."""

from __future__ import annotations

import fnmatch
import os
import re
import subprocess
from dataclasses import dataclass, field
from pathlib import Path
from typing import Iterable, Iterator

from .extract import Function, extract
from .languages import spec_for_path
from .toplevel import unit_for_row

SKIP_DIRS = {
    ".git", ".hg", ".svn", "node_modules", "__pycache__", ".venv", "venv",
    ".mypy_cache", ".pytest_cache", ".ruff_cache", ".tox", "dist", "build",
    "target", ".next", ".idea", ".vscode", "vendor",
}


# Below this many files, process start-up costs more than it saves.
PARALLEL_THRESHOLD = 300


@dataclass
class Options:
    patterns: list[str]
    regex: bool = False
    word: bool = False
    ignore_case: bool | None = None  # None = smart case
    any_pattern: bool = False  # OR instead of AND
    name_only: bool = False
    languages: set[str] | None = None
    globs: list[str] = field(default_factory=list)
    max_filesize: int = 2_000_000
    doc: bool = False  # include comments/attributes directly above functions
    top: bool = False  # also report hits outside functions


@dataclass
class Match:
    path: Path
    lang: str
    function: Function
    lines: list[str]  # the function's source lines
    hit_lines: list[int]  # 0-based line numbers (absolute) that matched
    name_hit: bool
    score: float


def compile_patterns(opts: Options) -> list[re.Pattern[str]]:
    out = []
    for p in opts.patterns:
        if opts.ignore_case is None:
            ic = p == p.lower()
        else:
            ic = opts.ignore_case
        src = p if opts.regex else re.escape(p)
        if opts.word:
            src = rf"\b(?:{src})\b"
        out.append(re.compile(src, re.IGNORECASE if ic else 0))
    return out


# ---------------------------------------------------------------------------
# File discovery
# ---------------------------------------------------------------------------


def iter_files(paths: Iterable[str], opts: Options) -> Iterator[Path]:
    seen: set[Path] = set()
    for raw in paths:
        p = Path(raw)
        if p.is_file():
            candidates = [p]
        elif p.is_dir():
            git = _git_files(p)
            candidates = git if git is not None else _walk_files(p)
        else:
            raise FileNotFoundError(raw)
        for f in candidates:
            if f in seen:
                continue
            seen.add(f)
            spec = spec_for_path(f)
            if spec is None:
                continue
            if opts.languages and spec.name not in opts.languages:
                continue
            if opts.globs and not _glob_ok(f, opts.globs):
                continue
            yield f


def _glob_ok(path: Path, globs: list[str]) -> bool:
    s = path.as_posix()
    includes = [g for g in globs if not g.startswith("!")]
    excludes = [g[1:] for g in globs if g.startswith("!")]
    def hit(g: str) -> bool:
        return fnmatch.fnmatch(s, g) or fnmatch.fnmatch(path.name, g)
    if any(hit(g) for g in excludes):
        return False
    return not includes or any(hit(g) for g in includes)


def _git_files(root: Path) -> list[Path] | None:
    """Files under root, honoring .gitignore. None if root is not inside a git work tree."""
    try:
        res = subprocess.run(
            ["git", "ls-files", "-z", "--cached", "--others", "--exclude-standard"],
            cwd=root, capture_output=True, check=True,
        )
    except (OSError, subprocess.CalledProcessError):
        return None
    files = []
    for rel in res.stdout.decode("utf-8", errors="surrogateescape").split("\0"):
        if rel:
            f = root / rel
            if f.is_file():  # skips deleted-but-tracked files and submodules
                files.append(_clean(f))
    return sorted(files)


def _walk_files(root: Path) -> list[Path]:
    files = []
    for dirpath, dirnames, filenames in os.walk(root):
        dirnames[:] = sorted(
            d for d in dirnames if d not in SKIP_DIRS and not d.startswith(".")
        )
        for name in filenames:
            files.append(_clean(Path(dirpath) / name))
    return sorted(files)


def _clean(p: Path) -> Path:
    # "./foo.py" -> "foo.py" for nicer output
    parts = p.parts
    return Path(*parts[1:]) if len(parts) > 1 and parts[0] == "." else p


# ---------------------------------------------------------------------------
# Matching
# ---------------------------------------------------------------------------


def decode_source(data: bytes) -> str:
    """Decode source text: UTF-8 (BOM stripped), else cp932 / Shift_JIS, else UTF-8 with
    replacement characters."""
    if data.startswith(b"\xef\xbb\xbf"):
        data = data[3:]
    for encoding in ("utf-8", "cp932"):
        try:
            return data.decode(encoding)
        except UnicodeDecodeError:
            pass
    return data.decode("utf-8", errors="replace")


def search_file(path: Path, pats: list[re.Pattern[str]], opts: Options) -> list[Match]:
    spec = spec_for_path(path)
    if spec is None:
        return []
    try:
        if path.stat().st_size > opts.max_filesize:
            return []
        source = path.read_bytes()
    except OSError:
        return []
    if b"\0" in source[:8000]:  # binary
        return []

    text = decode_source(source)
    combine = any if opts.any_pattern else all
    # Cheap whole-file prefilter before parsing. Not in name mode: anchors like ^ apply
    # to the qualified name there, not to the file.
    if not opts.name_only and not combine(p.search(text) for p in pats):
        return []

    str_lines = [ln.rstrip("\r") for ln in text.split("\n")]
    # Parse the decoded text as UTF-8 so names from cp932 files come out right.
    # Decoding keeps every newline, so line numbers are unchanged.
    tree, functions = extract(spec.name, text.encode("utf-8"), opts.doc, callbacks=opts.top)
    if not functions and not (opts.top and not opts.name_only):
        return []

    if opts.name_only:
        matches = []
        for fn in functions:
            # Match the bare name or the qualified one, so both `^test_` and
            # `Cache\.get` work.
            if combine(p.search(fn.name) or p.search(fn.qualname) for p in pats):
                matches.append(_make_match(path, spec.name, fn, str_lines, [], True))
        return matches

    # line number -> set of pattern indices that hit it
    hits: dict[int, set[int]] = {}
    for i, ln in enumerate(str_lines):
        for j, p in enumerate(pats):
            if p.search(ln):
                hits.setdefault(i, set()).add(j)
    hit_rows = sorted(hits)

    candidates: list[tuple[Function, list[int], bool]] = []
    for fn in functions:
        rows = [r for r in hit_rows if fn.start_line <= r <= fn.end_line]
        name_hit = any(p.search(fn.qualname) for p in pats)
        found = set().union(*(hits[r] for r in rows)) if rows else set()
        if opts.any_pattern:
            ok = bool(found)
        else:
            ok = len(found) == len(pats)
        if ok:
            candidates.append((fn, rows, name_hit))

    # Report each hit in its innermost function: drop an outer function when every one
    # of its hit lines is already shown inside a matching nested function.
    matches = []
    for fn, rows, name_hit in candidates:
        inner = [g for g, _, _ in candidates if fn.contains(g)]
        own = [r for r in rows if not any(g.start_line <= r <= g.end_line for g in inner)]
        if inner and not own:
            continue
        matches.append(_make_match(path, spec.name, fn, str_lines, own, name_hit))

    if opts.top:
        matches += _top_matches(path, spec.name, tree, functions, hits, str_lines, pats, opts)
        matches.sort(key=lambda m: (m.function.start_line, -m.function.end_line))
    return matches


def _top_matches(path, lang, tree, functions, hits, str_lines, pats, opts) -> list[Match]:
    """--top: hits outside every function, grouped by the statement that contains them."""
    groups: dict[tuple[int, int], tuple[object, list[int]]] = {}
    for r in sorted(hits):
        if any(f.start_line <= r <= f.end_line for f in functions):
            continue
        line = str_lines[r]
        col = len(line) - len(line.lstrip(" \t"))
        unit = unit_for_row(lang, tree, r, col, opts.doc)
        key = (unit.start_line, unit.end_line)
        groups.setdefault(key, (unit, []))[1].append(r)

    out = []
    for unit, rows in groups.values():
        found = set().union(*(hits[r] for r in rows))
        if not (found if opts.any_pattern else len(found) == len(pats)):
            continue
        fn = Function(
            name=unit.name,
            qualname=unit.qualname,
            kind="toplevel",
            node_type=unit.node_type,
            start_line=unit.start_line,
            end_line=unit.end_line,
        )
        name_hit = any(p.search(unit.qualname) for p in pats)
        out.append(_make_match(path, lang, fn, str_lines, rows, name_hit))
    return out


def _make_match(path, lang, fn: Function, str_lines, rows, name_hit) -> Match:
    body = str_lines[fn.start_line : fn.end_line + 1]
    n = max(len(body), 1)
    # Simple relevance: name hits weigh a lot, then hit density.
    score = (10.0 if name_hit else 0.0) + len(rows) + len(rows) / n
    return Match(path, lang, fn, body, rows, name_hit, score)


def _search_chunk(args: tuple[list[Path], list[re.Pattern[str]], Options]) -> list[Match]:
    files, pats, opts = args
    return [m for f in files for m in search_file(f, pats, opts)]


def search(paths: Iterable[str], opts: Options, jobs: int = 0) -> Iterator[Match]:
    """Yield matches in file order. jobs: worker processes (0 = auto, 1 = no parallelism)."""
    pats = compile_patterns(opts)
    files = list(iter_files(paths, opts))
    if jobs <= 0:
        jobs = min(os.cpu_count() or 1, 8)
    if jobs == 1 or len(files) < PARALLEL_THRESHOLD:
        for f in files:
            yield from search_file(f, pats, opts)
        return

    from concurrent.futures import ProcessPoolExecutor

    size = max(16, min(256, len(files) // (jobs * 8) or 1))
    chunks = [(files[i : i + size], pats, opts) for i in range(0, len(files), size)]
    with ProcessPoolExecutor(max_workers=jobs) as pool:
        for batch in pool.map(_search_chunk, chunks):
            yield from batch
