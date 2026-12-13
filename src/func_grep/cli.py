"""Command-line interface: func-grep PATTERN [PATH ...]"""

from __future__ import annotations

import argparse
import json
import os
import re
import sys
from typing import Iterable

from . import __version__
from .languages import LANGUAGES
from .search import Match, Options, compile_patterns, search


class Style:
    def __init__(self, enabled: bool):
        self.enabled = enabled

    def _wrap(self, code: str, s: str) -> str:
        return f"\x1b[{code}m{s}\x1b[0m" if self.enabled else s

    def path(self, s): return self._wrap("35", s)
    def lineno(self, s): return self._wrap("32", s)
    def name(self, s): return self._wrap("1;33", s)
    def dim(self, s): return self._wrap("2", s)
    def hit(self, s): return self._wrap("1;31", s)


def build_parser() -> argparse.ArgumentParser:
    p = argparse.ArgumentParser(
        prog="func-grep",
        description="Search code and get back the whole functions that match.",
        epilog=(
            "examples:\n"
            "  func-grep token                 functions that mention 'token'\n"
            "  func-grep -e cache -e expire    functions that mention both\n"
            "  func-grep -E 'retr(y|ies)' src  regex, only under src/\n"
            "  func-grep -n '^test_'  -E       match function names only\n"
            "  func-grep -l open -t python     list matching functions only\n"
        ),
        formatter_class=argparse.RawDescriptionHelpFormatter,
    )
    p.add_argument("pattern", nargs="?", help="text to search for (literal unless -E)")
    p.add_argument("paths", nargs="*", help="files or directories (default: .)")
    p.add_argument("-e", "--pattern", dest="extra", action="append", default=[],
                   metavar="PATTERN",
                   help="additional pattern; a function must match all of them (see --any)")
    p.add_argument("--any", action="store_true",
                   help="a function matching any pattern is enough (OR instead of AND)")
    p.add_argument("-E", "--regex", action="store_true", help="patterns are regular expressions")
    p.add_argument("-w", "--word", action="store_true", help="match whole words only")
    case = p.add_mutually_exclusive_group()
    case.add_argument("-i", "--ignore-case", action="store_true", help="case-insensitive")
    case.add_argument("-s", "--case-sensitive", action="store_true",
                      help="case-sensitive (default: smart case, insensitive if all lowercase)")
    p.add_argument("-n", "--name", action="store_true",
                   help="match against function names (Class.method) instead of bodies")
    p.add_argument("-d", "--doc", action="store_true",
                   help="include the comments and attributes directly above each function")
    p.add_argument("-T", "--top", action="store_true",
                   help="also report hits outside functions, as the statement or member "
                        "that contains them (class attributes, constants, imports, ...)")
    p.add_argument("-t", "--type", dest="types", action="append", default=[],
                   metavar="LANG", help=f"only these languages: {', '.join(LANGUAGES)}")
    p.add_argument("-g", "--glob", dest="globs", action="append", default=[],
                   help="include files matching glob; prefix with ! to exclude")
    out = p.add_argument_group("output")
    out.add_argument("-l", "--list", action="store_true",
                     help="print only location and name of each matching function")
    out.add_argument("-C", "--context", type=int, default=None, metavar="N",
                     help="print only matching lines with N lines of context, not whole functions")
    out.add_argument("--max-lines", type=int, default=0, metavar="N",
                     help="truncate each printed function after N lines (0 = no limit)")
    out.add_argument("-m", "--max-count", type=int, default=0, metavar="N",
                     help="stop after N functions")
    out.add_argument("--rank", action="store_true",
                     help="sort by relevance (name hits, number of hits) instead of file order")
    out.add_argument("--json", action="store_true", help="JSON Lines output, one function per line")
    out.add_argument("--color", choices=["auto", "always", "never"], default="auto")
    p.add_argument("-j", "--jobs", type=int, default=0, metavar="N",
                   help="worker processes (default: auto; 1 disables parallelism)")
    p.add_argument("--version", action="version", version=f"%(prog)s {__version__}")
    return p


def main(argv: list[str] | None = None) -> int:
    parser = build_parser()
    args = parser.parse_args(argv)
    # Never crash on characters stdout's encoding cannot show (a cp932 console or pipe
    # on Windows, undecodable file names): print "?" instead.
    if hasattr(sys.stdout, "reconfigure"):
        sys.stdout.reconfigure(errors="replace")

    patterns = ([args.pattern] if args.pattern is not None else []) + args.extra
    paths = list(args.paths)
    if args.extra and args.pattern is not None:
        # With -e, the positional is a path, like grep.
        patterns = args.extra
        paths = [args.pattern] + paths
    if not patterns:
        parser.error("no pattern given")
    if any(p == "" for p in patterns):
        parser.error("empty pattern")
    unknown = [t for t in args.types if t not in LANGUAGES]
    if unknown:
        parser.error(f"unknown language(s): {', '.join(unknown)} (choose from {', '.join(LANGUAGES)})")

    opts = Options(
        patterns=patterns,
        regex=args.regex,
        word=args.word,
        ignore_case=True if args.ignore_case else False if args.case_sensitive else None,
        any_pattern=args.any,
        name_only=args.name,
        languages=set(args.types) or None,
        globs=args.globs,
        doc=args.doc,
        top=args.top,
    )
    try:
        pats = compile_patterns(opts)
    except re.error as e:
        print(f"func-grep: bad regex: {e}", file=sys.stderr)
        return 2

    color = args.color == "always" or (
        args.color == "auto" and sys.stdout.isatty() and "NO_COLOR" not in os.environ
    )
    style = Style(color and not args.json)

    try:
        results: Iterable[Match] = search(paths or ["."], opts, jobs=args.jobs)
        if args.rank:
            results = sorted(results, key=lambda m: -m.score)
        count = 0
        for m in results:
            if args.json:
                print(json.dumps(_to_json(m), ensure_ascii=False))
            elif args.list:
                print(_header(m, style))
            else:
                if count:
                    print()
                print(_header(m, style))
                _print_body(m, pats, style, args.context, args.max_lines)
            count += 1
            if args.max_count and count >= args.max_count:
                break
            sys.stdout.flush()
    except FileNotFoundError as e:
        print(f"func-grep: {e}: no such file or directory", file=sys.stderr)
        return 2
    except BrokenPipeError:
        # e.g. piped into `head`
        sys.stderr.close()
        return 0
    except KeyboardInterrupt:
        return 130
    return 0 if count else 1


def _header(m: Match, style: Style) -> str:
    f = m.function
    loc = f"{m.path.as_posix()}:{f.start_line + 1}-{f.end_line + 1}"
    info = f"{m.lang} {f.kind}"
    if m.hit_lines:
        n = len(m.hit_lines)
        info += f", {n} hit{'s' if n != 1 else ''}"
    return f"{style.path(loc)}  {style.name(f.qualname)}  {style.dim('(' + info + ')')}"


def _print_body(m: Match, pats, style: Style, context: int | None, max_lines: int) -> None:
    start = m.function.start_line
    width = len(str(m.function.end_line + 1))
    hit_set = set(m.hit_lines)

    if context is None or not m.hit_lines:
        rows = list(range(len(m.lines)))
    else:
        keep = {0}  # always show the signature line
        for r in m.hit_lines:
            for k in range(r - start - context, r - start + context + 1):
                if 0 <= k < len(m.lines):
                    keep.add(k)
        rows = sorted(keep)

    shown = 0
    prev = None
    for k in rows:
        if max_lines and shown >= max_lines:
            print(style.dim(f"{'':>{width}} ┆ … ({len(rows) - shown} more lines)"))
            break
        if prev is not None and k != prev + 1:
            print(style.dim(f"{'':>{width}} ┆"))
        abs_row = start + k
        line = m.lines[k]
        num = f"{abs_row + 1:>{width}}"
        if abs_row in hit_set:
            line = _highlight(line, pats, style)
            num = style.lineno(num)
        else:
            num = style.dim(num)
        print(f"{num} {style.dim('│')} {line}")
        shown += 1
        prev = k


def _highlight(line: str, pats, style: Style) -> str:
    if not style.enabled:
        return line
    spans = sorted((mt.start(), mt.end()) for p in pats for mt in p.finditer(line) if mt.end() > mt.start())
    out, pos = [], 0
    for s, e in spans:
        if s < pos:
            s = pos
        if s >= e:
            continue
        out.append(line[pos:s])
        out.append(style.hit(line[s:e]))
        pos = e
    out.append(line[pos:])
    return "".join(out)


def _to_json(m: Match) -> dict:
    f = m.function
    return {
        "path": m.path.as_posix(),
        "language": m.lang,
        "name": f.name,
        "qualname": f.qualname,
        "kind": f.kind,
        "node_type": f.node_type,
        "start_line": f.start_line + 1,
        "end_line": f.end_line + 1,
        "hit_lines": [r + 1 for r in m.hit_lines],
        "name_hit": m.name_hit,
        "score": round(m.score, 3),
        "code": "\n".join(m.lines),
    }


if __name__ == "__main__":
    sys.exit(main())
