"""The Rust port (rust/) must produce byte-identical output to the Python version.

Skipped when cargo is not installed.
"""

import shutil
import subprocess
import sys
import textwrap
from pathlib import Path

import pytest

ROOT = Path(__file__).resolve().parent.parent
RUST_DIR = ROOT / "rust"

pytestmark = pytest.mark.skipif(shutil.which("cargo") is None, reason="cargo not installed")

FILES = {
    "app.py": """\
        import os

        @decorator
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
                if self.expired(key):  # キャッシュ切れ
                    return None
                return self.store[key]

            def expired(self, key):
                return False
        """,
    "web/app.js": """\
        export function fetchUser(id) {
          return fetch(`/users/${id}`);
        }
        const retry = async (fn, n) => { for (let i = 0; i < n; i++) { try { return await fn() } catch {} } };
        class Widget {
          render() { return null }
          handle = () => { fetchUser(1) }
        }
        [1, 2].map((x) => fetchUser(x));
        """,
    "web/view.tsx": """\
        export const App = () => {
          return <div onClick={() => go()}>hi</div>;
        };
        namespace NS { export function inner(): number { return retry() } }
        """,
    "server.go": """\
        package main

        func Hello() string { return "hi" }

        func (s *Server) Start() error {
            return retry(s.listen)
        }
        """,
    "lib.rs": """\
        fn free() -> u32 { retry(1) }
        impl Store { pub fn get(&self, key: &str) -> Option<&str> { self.map.get(key) } }
        mod m { fn hidden() {} }
        """,
    "Svc.java": """\
        public class Svc {
            public Svc() {}
            void run() {
                System.out.println("retry");
            }
            interface Cb { void call(); }
        }
        """,
    "native.c": "static int add(int a, int b) { return a + b; }\nint decl(void);\n",
    "native.cpp": "namespace ns { class K { public: int get() const { return 1; } }; }\n",
    "tool.rb": "module M\n  class C\n    def retry_it\n      retry\n    end\n    def self.build; end\n  end\nend\n",
    "notes.txt": "retry retry\n",
    "node_modules/dep.js": "function retry() {}\n",
    ".hidden/x.py": "def retry(): pass\n",
    "sjis.py": "def 挨拶(name):\r\n    return f'こんにちは {name}'  # retry\r\n".encode("cp932"),
    "bom.js": b"\xef\xbb\xbf" + "function 関数() { return '値' }\n".encode(),
    "spec.test.js": """\
        import { retry } from './retry';
        const LIMIT = 3; // retry limit

        describe('retry', () => {
          beforeEach(() => { reset(); });
          it('retries 3 times', async () => {
            await retry(fn, LIMIT);
            expect(fn).toHaveBeenCalledTimes(3);
          });
          describe('nested', () => {
            it('gives up', () => { retry(bad, 0); });
          });
        });
        """,
    "docs.go": """\
        package main

        // maxRetry is how often we retry.
        const maxRetry = 3

        // Retry calls f until it succeeds.
        // It gives up after maxRetry attempts.
        func Retry(f func() error) error {
            return nil
        }

        type Config struct {
            Retry int // retry count
        }

        func TestRetry(t *testing.T) {
            t.Run("retry ok", func(t *testing.T) { Retry(nil) })
        }

        var handler = run(func() { Retry(nil) })
        """,
    "attrs.rs": """\
        /// Retry the operation.
        #[inline]
        pub fn retry() {}

        // not a doc for anything

        const RETRY: u32 = 3;

        impl Client {
            /// how often to retry
            const MAX_RETRY: u32 = 5;
        }

        rgtest!(retry_case, |dir: Dir, mut cmd: TestCommand| {
            cmd.arg("--retry");
        });
        """,
    "model.py": """\
        import retry_lib
        from x import retry as r

        RETRIES = {
            "retry": 3,
        }


        class Model(Base):  # retry-aware
            #: number of retries
            retries = 3

            # helper below
            def retry(self):
                pass

            if RETRY_ENABLED:
                retry_mode = "fast"
        """,
    "spec.rb": """\
        RETRY = 3
        describe Client do
          it "retries" do
            client.retry
          end
        end
        """,
    "big.py": "".join(f"def f{i}(x):\n    return x + {i}  # retry\n\n" for i in range(50)),
}

CASES = [
    ["retry"],
    ["Retry"],
    ["-i", "RETRY"],
    ["-s", "retry"],
    ["-w", "get"],
    ["-e", "open", "-e", "write"],
    ["--any", "-e", "parse", "-e", "store"],
    ["dump"],
    ["data"],
    ["-n", "-E", "^Cache\\."],
    ["-n", "-E", "^(get|f1\\d)$"],
    ["-n", "."],
    ["-l", "-E", "re(try|turn)"],
    ["-C", "0", "store"],
    ["-C", "1", "retry", "big.py"],
    ["--max-lines", "2", "retry"],
    ["-m", "3", "retry"],
    ["--rank", "retry"],
    ["--rank", "-m", "2", "-n", "get"],
    ["--json", "retry"],
    ["--json", "-n", "Cache"],
    ["-t", "go", "-t", "rust", "retry"],
    ["-g", "web/*", "retry"],
    ["-g", "!*.js", "retry"],
    ["キャッシュ"],
    ["こんにちは"],
    ["--json", "-n", "挨拶|関数", "-E"],
    ["値"],
    ["retry", "app.py", "web"],
    ["-e", "retry", "web", "server.go"],
    ["-T", "retry"],
    ["-d", "retry"],
    ["-d", "-T", "retry"],
    ["-T", "-l", "-i", "RETRY"],
    ["-d", "-T", "--json", "-i", "retry"],
    ["-T", "-C", "0", "retry"],
    ["-T", "-e", "retry", "-e", "fn"],
    ["-T", "--any", "-e", "LIMIT", "-e", "maxRetry"],
    ["-T", "--rank", "-m", "4", "retry"],
    ["-T", "-n", "-E", "^it|t\\.Run"],
    ["-d", "-n", "Retry"],
    ["nothing_matches_this"],
    ["-E", "("],
    ["x", "no/such/path"],
]


@pytest.fixture(scope="module")
def rust_bin():
    subprocess.run(["cargo", "build", "--quiet"], cwd=RUST_DIR, check=True)
    return RUST_DIR / "target" / "debug" / "func-grep"


@pytest.fixture(scope="module")
def corpus(tmp_path_factory):
    root = tmp_path_factory.mktemp("corpus")
    for rel, src in FILES.items():
        p = root / rel
        p.parent.mkdir(parents=True, exist_ok=True)
        if isinstance(src, bytes):
            p.write_bytes(src)
        else:
            p.write_text(textwrap.dedent(src))
    return root


def run_both(rust_bin, cwd, args):
    py = subprocess.run([sys.executable, "-m", "func_grep", *args], cwd=cwd, capture_output=True)
    rs = subprocess.run([str(rust_bin), *args], cwd=cwd, capture_output=True)
    return py, rs


@pytest.mark.parametrize("color", ["never", "always"])
@pytest.mark.parametrize("args", CASES, ids=" ".join)
def test_same_output(rust_bin, corpus, args, color):
    py, rs = run_both(rust_bin, corpus, ["--color", color, *args])
    assert rs.returncode == py.returncode, (py.stderr, rs.stderr)
    assert rs.stdout.decode() == py.stdout.decode()


def test_same_output_in_git_repo(rust_bin):
    """Git mode (.gitignore honored) on this repository itself."""
    for args in (["-l", "-n", "."], ["--json", "-E", "def |fn |func "]):
        py, rs = run_both(rust_bin, ROOT, ["--color", "never", *args])
        assert py.returncode == 0
        assert rs.stdout.decode() == py.stdout.decode()
