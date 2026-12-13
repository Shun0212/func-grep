# func-grep

English | [日本語](README.ja.md)

A grep that answers with **whole functions instead of single lines**. Search a codebase and
get back every function that contains a match. Function boundaries come from a real parser
([tree-sitter](https://tree-sitter.github.io/)), not from indentation or regex guesses.

```console
$ func-grep parse
src/config.py:1-3  load_config  (python function, 1 hit)
1 │ def load_config(path):
2 │     with open(path) as f:
3 │         return parse(f.read())
```

Written in Rust. Prebuilt binaries for macOS, Linux and Windows need no toolchain.

## Installation

### One command

```sh
curl -fsSL https://raw.githubusercontent.com/Shun0212/func-grep/main/install.sh | sh
```

The script downloads a prebuilt binary from the latest
[GitHub Release](https://github.com/Shun0212/func-grep/releases) into `~/.local/bin`. No
Rust toolchain is needed. Binaries are available for macOS (Apple Silicon, Intel), Linux
(x86_64, arm64) and Windows (download the zip from the release page). On other systems, or
if the download fails, the script builds from source with `cargo`. Run it again to update.

Options are environment variables: `FUNC_GREP_VARIANT=binary|source` to choose a method, `FUNC_GREP_VERSION=v0.1.0` to pin a release, and `FUNC_GREP_INSTALL_DIR` to change
where the binary goes.

While the repository is private, the `curl` URL is not reachable. Clone it with your own
GitHub access and run the script from the clone instead. With the
[GitHub CLI](https://cli.github.com/) logged in, it still downloads the prebuilt binary:

```sh
git clone https://github.com/Shun0212/func-grep && sh func-grep/install.sh
```

`cargo install --git` does not work for this repository: it uses SHA-256 git object IDs,
which cargo cannot fetch. The script uses plain `git clone`, which can.

### From source

Requires a Rust toolchain ([rustup](https://rustup.rs/)) and a C compiler, because the
tree-sitter grammars are compiled from C. macOS needs the Xcode Command Line Tools
(`xcode-select --install`). On Debian/Ubuntu, install `build-essential`.

```sh
cargo install --path . --locked
```

This puts `func-grep` in `~/.cargo/bin`, which rustup adds to your `PATH`. To update after
changing the source, run the same command again.

## Usage

```sh
func-grep PATTERN [PATH ...]
```

With no PATH, the current directory is searched. Inside a git repository, `.gitignore` is
respected. Outside one, `node_modules`, `.venv`, `dist`, `build`, `target`, `vendor` and
hidden directories are skipped.

| Example | Meaning |
|---|---|
| `func-grep token` | functions that contain `token` |
| `func-grep -e cache -e expire` | functions that contain **both** `cache` and `expire` (AND) |
| `func-grep --any -e cache -e expire` | functions that contain either one (OR) |
| `func-grep -E 'retr(y\|ies)' src` | regular expression, only under `src/` |
| `func-grep -w id` | whole-word match |
| `func-grep -n -E '^test_'` | match **function names** instead of bodies (the bare name or `Class.method`) |
| `func-grep -d Retry` | also include the doc comments and attributes (`#[...]`) directly above each function |
| `func-grep -T timeout` | also report hits **outside functions** (see below) |
| `func-grep -l open -t python` | list location and name of each matching function only |
| `func-grep -C 2 open` | show only matching lines with 2 lines of context, plus the signature |
| `func-grep --max-lines 20 open` | cut each printed function after 20 lines |
| `func-grep --rank -m 5 open` | top 5 by relevance (name match first, then number of hits) |
| `func-grep -g 'src/**' -g '!*_test.go' open` | filter files by glob; `!` excludes |
| `func-grep --json open` | JSON Lines output, for scripts and LLM tools |

Notes:

- As in grep, when you use `-e`, the first positional argument is a path, not a pattern.
- Smart case: case-insensitive when the pattern is all lowercase. Use `-i` or `-s` to force
  either mode.
- Nested functions: a hit belongs to the innermost function containing it. An outer function
  is shown only if it has hits of its own outside its nested functions.
- Anonymous functions passed inline (`arr.map(x => ...)`) are not reported separately; their
  hits count toward the enclosing function.
- Exit codes: `0` match found, `1` no match, `2` error.
- Large trees are searched in parallel automatically. Use `-j N` to set the number of
  workers, or `-j 1` to disable parallelism.
- Run `func-grep --help` for the full list of options.

### Hits outside functions (`-T`, `--top`)

By default only hits inside named functions are reported. With `-T`, every hit is reported:

- A hit in an **anonymous callback** passed to a call is reported as that callback, named
  after the call. Test frameworks read naturally this way:
  `describe('api').it('fetches user')`, `t.Run("ok")`, `it "works"` (Ruby).
  Only callbacks outside named functions count. An `ids.map(x => ...)` inside a function
  still belongs to that function.
- Any other hit is reported as the **statement or member that contains it**: an import, a
  constant, a class attribute, a struct definition, a config dict.
- A hit on the header of a class or compound statement (`class Model(Base):`) returns only
  the header, not the whole body.

These results have kind `callback` or `toplevel`. Combine with `-d` to attach doc comments
to constants and types as well. With `-n`, callbacks can be searched by name
(`func-grep -T -n "it('fetches"`).

In a test on four real repositories (flask, gin, axios, ripgrep), the default mode
returned blocks covering 48% of the lines `rg` finds, `-d` 53%, and `-T` 100%.

### JSON output

One object per line. Line numbers are 1-based.

```json
{"path": "src/config.py", "language": "python", "name": "load_config", "qualname": "load_config",
 "kind": "function", "node_type": "function_definition", "start_line": 1, "end_line": 3,
 "hit_lines": [3], "name_hit": false, "score": 1.333, "code": "def load_config(path):\n..."}
```

## Supported languages

| Language | Extensions | What counts as a function |
|---|---|---|
| Python | `.py` `.pyi` | `def` / `async def`, decorators included |
| JavaScript | `.js` `.mjs` `.cjs` `.jsx` | function declarations, methods, arrow functions and function expressions assigned to a variable or property |
| TypeScript | `.ts` `.mts` `.cts` `.tsx` | same as JavaScript; namespaces become part of the qualified name |
| Go | `.go` | functions and methods (`Receiver.Method`) |
| Rust | `.rs` | `fn`, including inside `impl`, `trait` and `mod` |
| Java | `.java` | methods and constructors that have a body |
| C / C++ | `.c` `.h` / `.cc` `.cpp` `.cxx` `.hpp` `.hh` `.hxx` | function definitions, including inside class, struct and namespace |
| Ruby | `.rb` | `def` and `def self.x` |

`.h` files are parsed as C.

## File encodings

Source files are read as UTF-8, with or without a BOM. A file that is not valid UTF-8 is
read as **cp932 (Shift_JIS)**, so Japanese code written on Windows can be searched and is
printed correctly. Anything else falls back to UTF-8 with replacement characters (`�`). Line
endings can be LF or CRLF.

Output is always UTF-8.

## Platforms

- **macOS**: tested on Apple Silicon. The whole test suite passes.
- **Linux**: the whole test suite passes in CI (Ubuntu). Prebuilt binaries are static
  (musl), so they run on any distribution.
- **Windows**: the whole test suite passes in CI. Paths are printed with `/`, as on other
  systems.

## Performance

Measured on an Apple Silicon Mac:

| | Time |
|---|---|
| Typical repository (130–540 files: flask, gin, axios, ripgrep) | 13–42 ms |
| Same, with `-d -T` | +0–7 ms |
| Large tree (about 27,000 files: Python stdlib plus site-packages), body search | 0.8 s |
| Large tree, first match only (`-m 1`) | 0.4 s |
| Large tree, name search (`-n Session.request`) | 1.5 s |
| Large tree, name search for a common word (`-n '^test_'`) | 6.4 s |

Name search has to parse files to find function names, so it is slower than body search.
Files whose text cannot contain a matching name are skipped without parsing. Patterns with
no fixed text to look for, like `-n -E '^_[a-z]+_$'`, still parse every file (about 16 s
here).

Patterns use the [`regex`](https://docs.rs/regex) crate, which has no backreferences or
lookaround (`(?=...)`). Patterns that use them are rejected with exit code 2.

## Development

```sh
cargo test
```

- `src/extract.rs` has unit tests for function extraction in every language.
- `tests/cli.rs` runs the binary on small repositories and checks its behavior.
- `tests/golden.rs` runs about 40 command lines on the files in `tests/corpus/` and compares
  the output byte for byte with `tests/golden/`. After an intended output change,
  regenerate them with `FUNC_GREP_BLESS=1 cargo test --test golden` and review the diff.

To add a language, add a `LangSpec` to `LANGUAGES` in `src/lang.rs`. If its names need
special handling, add a branch in `function_name` or `container_name`.

## License

MIT
