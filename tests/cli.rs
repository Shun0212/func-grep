//! Behavior tests: run the func-grep binary on small repositories in a temp directory.

use std::fs;
use std::path::Path;
use std::process::Command;

use serde_json::Value;
use tempfile::TempDir;

const APP_PY: &str = "def load_config(path):
    with open(path) as f:
        return parse(f.read())


def save_config(path, data):
    def encode():
        return dump(data)
    with open(path, \"w\") as f:
        f.write(encode())


class Cache:
    def get(self, key):
        if self.expired(key):
            return None
        return self.store[key]

    def expired(self, key):
        return False
";

/// A small repository: app.py, a JS file, a non-code file and a vendored dependency.
fn repo() -> TempDir {
    let dir = tempfile::tempdir().unwrap();
    write(dir.path(), "app.py", APP_PY);
    write(dir.path(), "notes.txt", "open open open\n");
    write(dir.path(), "node_modules/dep.js", "function open() {}\n");
    write(dir.path(), "web.js", "export function fetchUser(id) {\n  return fetch(`/users/${id}`);\n}\n");
    dir
}

fn write(root: &Path, rel: &str, content: impl AsRef<[u8]>) {
    let p = root.join(rel);
    fs::create_dir_all(p.parent().unwrap()).unwrap();
    fs::write(p, content).unwrap();
}

/// (exit code, stdout) of `func-grep --color never ARGS` run in `dir`.
fn run(dir: &TempDir, args: &[&str]) -> (i32, String) {
    let out = Command::new(env!("CARGO_BIN_EXE_func-grep"))
        .args(["--color", "never"])
        .args(args)
        .current_dir(dir.path())
        .output()
        .unwrap();
    (out.status.code().unwrap(), String::from_utf8(out.stdout).unwrap())
}

/// Parsed --json output.
fn jsonl(dir: &TempDir, args: &[&str]) -> Vec<Value> {
    let mut all = vec!["--json"];
    all.extend_from_slice(args);
    run(dir, &all).1.lines().map(|l| serde_json::from_str(l).unwrap()).collect()
}

fn qualnames(res: &[Value]) -> Vec<&str> {
    res.iter().map(|r| r["qualname"].as_str().unwrap()).collect()
}

fn span(r: &Value) -> (u64, u64) {
    (r["start_line"].as_u64().unwrap(), r["end_line"].as_u64().unwrap())
}

#[test]
fn returns_whole_function() {
    let d = repo();
    let (code, out) = run(&d, &["parse"]);
    assert_eq!(code, 0);
    assert_eq!(out.lines().next().unwrap(), "app.py:1-3  load_config  (python function, 1 hit)");
    assert!(out.contains("3 │         return parse(f.read())"));
}

#[test]
fn no_match_exits_1() {
    assert_eq!(run(&repo(), &["nothing_like_this"]), (1, String::new()));
}

#[test]
fn and_semantics() {
    let res = jsonl(&repo(), &["-e", "open", "-e", "write"]);
    assert_eq!(qualnames(&res), ["save_config"]);
}

#[test]
fn any_semantics() {
    let res = jsonl(&repo(), &["--any", "-e", "parse", "-e", "store"]);
    assert_eq!(qualnames(&res), ["load_config", "Cache.get"]);
}

#[test]
fn innermost_function_reported() {
    let d = repo();
    assert_eq!(qualnames(&jsonl(&d, &["dump"])), ["save_config.encode"]);
    // the outer function is still reported when it has hits of its own
    assert_eq!(qualnames(&jsonl(&d, &["-e", "data"])), ["save_config", "save_config.encode"]);
}

#[test]
fn name_mode() {
    let res = jsonl(&repo(), &["-n", "-E", "^Cache\\."]);
    assert_eq!(qualnames(&res), ["Cache.get", "Cache.expired"]);
}

#[test]
fn smart_case() {
    let d = repo();
    // "Cache" only appears in the class line, outside any function body
    assert!(jsonl(&d, &["cache"]).is_empty());
    assert_eq!(jsonl(&d, &["-n", "cache"]).len(), 2);
    assert!(jsonl(&d, &["-n", "cAche"]).is_empty());
}

#[test]
fn whole_word() {
    let d = repo();
    assert_eq!(qualnames(&jsonl(&d, &["-w", "key"])), ["Cache.get", "Cache.expired"]);
    assert!(jsonl(&d, &["-w", "ke"]).is_empty());
}

#[test]
fn skips_vendor_dirs_and_unknown_files() {
    let res = jsonl(&repo(), &["open"]);
    assert!(res.iter().all(|r| r["path"] == "app.py"), "{res:?}");
}

#[test]
fn language_filter_and_glob() {
    let d = repo();
    assert_eq!(qualnames(&jsonl(&d, &["-t", "javascript", "fetch"])), ["fetchUser"]);
    assert!(jsonl(&d, &["-g", "!*.js", "fetch"]).is_empty());
}

#[test]
fn list_and_context() {
    let d = repo();
    assert_eq!(run(&d, &["-l", "store"]).1, "app.py:14-17  Cache.get  (python method, 1 hit)\n");
    let out = run(&d, &["-C", "0", "store"]).1;
    let lines: Vec<&str> = out.lines().skip(1).collect();
    assert_eq!(lines, ["14 │     def get(self, key):", "   ┆", "17 │         return self.store[key]"]);
}

#[test]
fn rank() {
    let res = jsonl(&repo(), &["--rank", "expired"]);
    assert_eq!(res[0]["qualname"], "Cache.expired");
}

#[test]
fn errors_exit_2() {
    let d = repo();
    assert_eq!(run(&d, &["-E", "("]).0, 2);
    assert_eq!(run(&d, &["x", "does/not/exist"]).0, 2);
}

#[test]
fn parallel_matches_sequential() {
    let d = repo();
    for i in 0..300 {
        write(d.path(), &format!("m{i:03}.py"), format!("def f{i}():\n    return 'needle'\n"));
    }
    let seq = jsonl(&d, &["-j", "1", "needle"]);
    let par = jsonl(&d, &["-j", "4", "needle"]);
    assert_eq!(seq.len(), 300);
    assert_eq!(par, seq);
}

#[test]
fn respects_gitignore_in_git_repos() {
    let d = repo();
    write(d.path(), ".gitignore", "ignored.py\n");
    write(d.path(), "ignored.py", "def hidden():\n    return parse()\n");
    let git = |args: &[&str]| Command::new("git").args(args).current_dir(d.path()).output().unwrap();
    // Outside a git repository .gitignore is not consulted.
    assert_eq!(qualnames(&jsonl(&d, &["parse"])), ["load_config", "hidden"]);
    assert!(git(&["init", "-q"]).status.success());
    assert_eq!(qualnames(&jsonl(&d, &["parse"])), ["load_config"]);
}

#[test]
fn cp932_source() {
    let d = repo();
    // "def 挨拶(name):\r\n    return f'こんにちは {name}'  # 日本語のコメント\r\n" in cp932
    let (sjis, _, bad) = encoding_rs::SHIFT_JIS
        .encode("def 挨拶(name):\r\n    return f'こんにちは {name}'  # 日本語のコメント\r\n");
    assert!(!bad);
    write(d.path(), "sjis.py", sjis);
    let res = jsonl(&d, &["こんにちは"]);
    assert_eq!(res.len(), 1);
    assert_eq!((res[0]["path"].as_str(), res[0]["qualname"].as_str()), (Some("sjis.py"), Some("挨拶")));
    assert_eq!(res[0]["hit_lines"], serde_json::json!([2]));
    assert_eq!(res[0]["code"], "def 挨拶(name):\n    return f'こんにちは {name}'  # 日本語のコメント");
    assert_eq!(qualnames(&jsonl(&d, &["-n", "挨拶"])), ["挨拶"]);
}

#[test]
fn utf8_bom_source() {
    let d = repo();
    let mut src = b"\xef\xbb\xbf".to_vec();
    src.extend_from_slice("def 関数():\n    return '値'\n".as_bytes());
    write(d.path(), "bom.py", src);
    let res = jsonl(&d, &["値"]);
    assert_eq!(qualnames(&res), ["関数"]);
    assert_eq!(res[0]["start_line"], 1);
    assert!(res[0]["code"].as_str().unwrap().starts_with("def"));
}

const DOC_GO: &str = "package main

// Retry calls f until it succeeds.
// It gives up after three attempts.
func Retry(f func() error) error {
    return nil
}

x := 1 // trailing comment, not a doc comment
func Other() {}
";

#[test]
fn doc_includes_comments_above_function() {
    let d = repo();
    write(d.path(), "doc.go", DOC_GO);
    // the comment is outside the function by default
    assert!(jsonl(&d, &["gives up"]).is_empty());
    let res = jsonl(&d, &["-d", "gives up"]);
    assert_eq!(qualnames(&res), ["Retry"]);
    assert_eq!(span(&res[0]), (3, 7));
    // a trailing comment on a code line is not a doc comment
    let res = jsonl(&d, &["-d", "-n", "Other"]);
    assert_eq!(span(&res[0]), (10, 10));
}

#[test]
fn doc_includes_rust_attributes() {
    let d = repo();
    write(d.path(), "a.rs", "/// Retry it.\n#[inline]\npub fn retry() {}\n\n// unrelated\n\nfn other() {}\n");
    let res = jsonl(&d, &["-d", "-n", "-E", "retry|other"]);
    let got: Vec<(&str, u64)> =
        res.iter().map(|r| (r["qualname"].as_str().unwrap(), span(r).0)).collect();
    assert_eq!(got, [("retry", 1), ("other", 7)]);
}

const TOP_PY: &str = "import os
DEFAULTS = {
    \"timeout\": 3,
}


class Client(Base):
    timeout = 5

    def get(self):
        return self.timeout
";

#[test]
fn top_reports_statements_outside_functions() {
    let d = repo();
    write(d.path(), "client.py", TOP_PY);
    assert_eq!(qualnames(&jsonl(&d, &["-g", "client.py", "timeout"])), ["Client.get"]);
    let res = jsonl(&d, &["-g", "client.py", "-T", "timeout"]);
    let got: Vec<(&str, &str, (u64, u64))> = res
        .iter()
        .map(|r| (r["qualname"].as_str().unwrap(), r["kind"].as_str().unwrap(), span(r)))
        .collect();
    assert_eq!(
        got,
        [
            ("DEFAULTS", "toplevel", (2, 4)),
            ("Client.timeout", "toplevel", (8, 8)),
            ("Client.get", "method", (10, 11)),
        ]
    );
    // a hit on a class header returns only the header, not the whole class
    let res = jsonl(&d, &["-g", "client.py", "-T", "Base"]);
    assert_eq!(qualnames(&res), ["Client"]);
    assert_eq!(span(&res[0]), (7, 7));
}

const SPEC_JS: &str = "describe('api', () => {
  it('fetches', async () => {
    await fetchUser(1);
    expect(fetchUser).toHaveBeenCalled();
  });
});
[1, 2].forEach((x) => fetchUser(x));
";

#[test]
fn top_reports_test_callbacks() {
    let d = repo();
    write(d.path(), "api.test.js", SPEC_JS);
    // only anonymous functions: nothing by default
    assert!(jsonl(&d, &["-g", "api.test.js", "fetchUser"]).is_empty());
    let res = jsonl(&d, &["-g", "api.test.js", "-T", "fetchUser"]);
    let got: Vec<(&str, &str, (u64, u64), String)> = res
        .iter()
        .map(|r| {
            (
                r["qualname"].as_str().unwrap(),
                r["kind"].as_str().unwrap(),
                span(r),
                r["hit_lines"].to_string(),
            )
        })
        .collect();
    assert_eq!(
        got,
        [
            ("describe('api').it('fetches')", "callback", (2, 5), "[3,4]".to_string()),
            ("[1, 2].forEach()", "callback", (7, 7), "[7]".to_string()),
        ]
    );
    // callbacks can be searched by name
    let res = jsonl(&d, &["-g", "api.test.js", "-T", "-n", "it('fetches')"]);
    assert_eq!(qualnames(&res), ["describe('api').it('fetches')"]);
}

#[test]
fn callbacks_inside_named_functions_stay_with_them() {
    let d = repo();
    write(d.path(), "m.js", "function load() {\n  return ids.map((id) => fetchUser(id));\n}\n");
    assert_eq!(qualnames(&jsonl(&d, &["-g", "m.js", "-T", "fetchUser"])), ["load"]);
}
