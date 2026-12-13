import json
import textwrap

import pytest

from func_grep.cli import main

PY = """\
def load_config(path):
    with open(path) as f:
        return parse(f.read())


def save_config(path, data):
    def encode():
        return dump(data)
    with open(path, "w") as f:
        f.write(encode())


class Cache:
    def get(self, key):
        if self.expired(key):
            return None
        return self.store[key]

    def expired(self, key):
        return False
"""


@pytest.fixture
def repo(tmp_path, monkeypatch):
    (tmp_path / "app.py").write_text(PY)
    (tmp_path / "notes.txt").write_text("open open open\n")
    (tmp_path / "node_modules").mkdir()
    (tmp_path / "node_modules" / "dep.js").write_text("function open() {}\n")
    (tmp_path / "web.js").write_text(
        textwrap.dedent(
            """\
            export function fetchUser(id) {
              return fetch(`/users/${id}`);
            }
            """
        )
    )
    monkeypatch.chdir(tmp_path)
    return tmp_path


def run(capsys, *argv):
    code = main(["--color", "never", *argv])
    return code, capsys.readouterr().out


def jsonl(capsys, *argv):
    code, out = run(capsys, "--json", *argv)
    return code, [json.loads(l) for l in out.splitlines()]


def test_returns_whole_function(repo, capsys):
    code, out = run(capsys, "parse")
    assert code == 0
    assert out.splitlines()[0] == "app.py:1-3  load_config  (python function, 1 hit)"
    assert "3 │         return parse(f.read())" in out


def test_no_match_exit_code(repo, capsys):
    code, out = run(capsys, "nothing_like_this")
    assert code == 1 and out == ""


def test_and_semantics(repo, capsys):
    _, res = jsonl(capsys, "-e", "open", "-e", "write")
    assert [r["qualname"] for r in res] == ["save_config"]


def test_any_semantics(repo, capsys):
    _, res = jsonl(capsys, "--any", "-e", "parse", "-e", "store")
    assert [r["qualname"] for r in res] == ["load_config", "Cache.get"]


def test_innermost_function_reported(repo, capsys):
    _, res = jsonl(capsys, "dump")
    assert [r["qualname"] for r in res] == ["save_config.encode"]
    # outer function is still reported when it has its own hits
    _, res = jsonl(capsys, "-e", "data")
    assert [r["qualname"] for r in res] == ["save_config", "save_config.encode"]


def test_name_mode(repo, capsys):
    _, res = jsonl(capsys, "-n", "-E", "^Cache\\.")
    assert [r["qualname"] for r in res] == ["Cache.get", "Cache.expired"]


def test_smart_case(repo, capsys):
    # "Cache" only appears in the class line, outside any function body
    _, res = jsonl(capsys, "cache")
    assert res == []
    _, res = jsonl(capsys, "-n", "cache")
    assert len(res) == 2
    _, res = jsonl(capsys, "-n", "cAche")
    assert res == []


def test_word(repo, capsys):
    _, res = jsonl(capsys, "-w", "key")
    assert [r["qualname"] for r in res] == ["Cache.get", "Cache.expired"]
    _, res = jsonl(capsys, "-w", "ke")
    assert res == []


def test_skips_vendor_dirs_and_unknown_files(repo, capsys):
    _, res = jsonl(capsys, "open")
    assert {r["path"] for r in res} == {"app.py"}


def test_language_filter_and_glob(repo, capsys):
    _, res = jsonl(capsys, "-t", "javascript", "fetch")
    assert [r["qualname"] for r in res] == ["fetchUser"]
    _, res = jsonl(capsys, "-g", "!*.js", "fetch")
    assert res == []


def test_list_and_context(repo, capsys):
    _, out = run(capsys, "-l", "store")
    assert out == "app.py:14-17  Cache.get  (python method, 1 hit)\n"
    _, out = run(capsys, "-C", "0", "store")
    assert out.splitlines()[1:] == [
        "14 │     def get(self, key):",
        "   ┆",
        "17 │         return self.store[key]",
    ]


def test_rank(repo, capsys):
    _, res = jsonl(capsys, "--rank", "expired")
    assert res[0]["qualname"] == "Cache.expired"


def test_bad_regex(repo, capsys):
    assert main(["-E", "("]) == 2


def test_missing_path(repo, capsys):
    assert main(["x", "does/not/exist"]) == 2


def test_parallel_matches_sequential(repo, capsys, monkeypatch):
    for i in range(20):
        (repo / f"m{i:02}.py").write_text(f"def f{i}():\n    return 'needle'\n")
    _, seq = jsonl(capsys, "-j", "1", "needle")
    monkeypatch.setattr("func_grep.search.PARALLEL_THRESHOLD", 0)
    _, par = jsonl(capsys, "-j", "2", "needle")
    assert len(seq) == 20 and par == seq


SJIS = "def 挨拶(name):\r\n    return f'こんにちは {name}'  # 日本語のコメント\r\n"


def test_cp932_source(repo, capsys):
    (repo / "sjis.py").write_bytes(SJIS.encode("cp932"))
    _, res = jsonl(capsys, "こんにちは")
    assert [(r["path"], r["qualname"], r["hit_lines"]) for r in res] == [("sjis.py", "挨拶", [2])]
    assert res[0]["code"] == "def 挨拶(name):\n    return f'こんにちは {name}'  # 日本語のコメント"
    _, res = jsonl(capsys, "-n", "挨拶")
    assert [r["qualname"] for r in res] == ["挨拶"]


def test_utf8_bom_source(repo, capsys):
    (repo / "bom.py").write_bytes(b"\xef\xbb\xbf" + "def 関数():\n    return '値'\n".encode())
    _, res = jsonl(capsys, "値")
    assert [(r["qualname"], r["start_line"], r["code"][:3]) for r in res] == [("関数", 1, "def")]


def test_output_to_cp932_stream_does_not_crash(repo, monkeypatch):
    import io
    import sys

    buf = io.BytesIO()
    monkeypatch.setattr(sys, "stdout", io.TextIOWrapper(buf, encoding="cp932"))
    assert main(["--color", "never", "-C", "0", "store"]) == 0  # output contains "┆"
    sys.stdout.flush()
    assert "?" in buf.getvalue().decode("cp932")


DOC_GO = """\
package main

// Retry calls f until it succeeds.
// It gives up after three attempts.
func Retry(f func() error) error {
    return nil
}

x := 1 // trailing comment, not a doc comment
func Other() {}
"""


def test_doc_includes_comments_above_function(repo, capsys):
    (repo / "doc.go").write_text(DOC_GO)
    _, res = jsonl(capsys, "gives up")
    assert res == []  # the comment is outside the function by default
    _, res = jsonl(capsys, "-d", "gives up")
    assert [(r["qualname"], r["start_line"], r["end_line"]) for r in res] == [("Retry", 3, 7)]
    # a trailing comment on a code line is not a doc comment
    _, res = jsonl(capsys, "-d", "-n", "Other")
    assert [(r["start_line"], r["end_line"]) for r in res] == [(10, 10)]


def test_doc_includes_rust_attributes(repo, capsys):
    (repo / "a.rs").write_text("/// Retry it.\n#[inline]\npub fn retry() {}\n\n// unrelated\n\nfn other() {}\n")
    _, res = jsonl(capsys, "-d", "-n", "retry|other", "-E")
    assert [(r["qualname"], r["start_line"]) for r in res] == [("retry", 1), ("other", 7)]


TOP_PY = """\
import os
DEFAULTS = {
    "timeout": 3,
}


class Client(Base):
    timeout = 5

    def get(self):
        return self.timeout
"""


def test_top_reports_statements_outside_functions(repo, capsys):
    (repo / "client.py").write_text(TOP_PY)
    _, res = jsonl(capsys, "-g", "client.py", "timeout")
    assert [r["qualname"] for r in res] == ["Client.get"]
    _, res = jsonl(capsys, "-g", "client.py", "-T", "timeout")
    assert [(r["qualname"], r["kind"], r["start_line"], r["end_line"]) for r in res] == [
        ("DEFAULTS", "toplevel", 2, 4),
        ("Client.timeout", "toplevel", 8, 8),
        ("Client.get", "method", 10, 11),
    ]
    # a hit on a class header returns only the header, not the whole class
    _, res = jsonl(capsys, "-g", "client.py", "-T", "Base")
    assert [(r["qualname"], r["start_line"], r["end_line"]) for r in res] == [("Client", 7, 7)]


SPEC_JS = """\
describe('api', () => {
  it('fetches', async () => {
    await fetchUser(1);
    expect(fetchUser).toHaveBeenCalled();
  });
});
[1, 2].forEach((x) => fetchUser(x));
"""


def test_top_reports_test_callbacks(repo, capsys):
    (repo / "api.test.js").write_text(SPEC_JS)
    _, res = jsonl(capsys, "-g", "api.test.js", "fetchUser")
    assert res == []  # only anonymous functions: nothing by default
    _, res = jsonl(capsys, "-g", "api.test.js", "-T", "fetchUser")
    assert [(r["qualname"], r["kind"], r["start_line"], r["end_line"], r["hit_lines"]) for r in res] == [
        ("describe('api').it('fetches')", "callback", 2, 5, [3, 4]),
        ("[1, 2].forEach()", "callback", 7, 7, [7]),
    ]
    # callbacks can be searched by name
    _, res = jsonl(capsys, "-g", "api.test.js", "-T", "-n", "it('fetches')")
    assert [r["qualname"] for r in res] == ["describe('api').it('fetches')"]


def test_callbacks_inside_named_functions_stay_with_them(repo, capsys):
    (repo / "m.js").write_text("function load() {\n  return ids.map((id) => fetchUser(id));\n}\n")
    _, res = jsonl(capsys, "-g", "m.js", "-T", "fetchUser")
    assert [r["qualname"] for r in res] == ["load"]
