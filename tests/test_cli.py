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
