import textwrap

import pytest

from func_grep.extract import extract_functions


def names(lang, src):
    fns = extract_functions(lang, textwrap.dedent(src).encode())
    return [(f.qualname, f.kind, f.start_line + 1, f.end_line + 1) for f in fns]


def test_python():
    src = """\
    import os

    @decorator
    def top(a):
        def inner():
            return a
        return inner

    class Foo:
        def bar(self):
            pass

        async def baz(self):
            pass
    """
    assert names("python", src) == [
        ("top", "function", 3, 7),
        ("top.inner", "function", 5, 6),
        ("Foo.bar", "method", 10, 11),
        ("Foo.baz", "method", 13, 14),
    ]


def test_javascript():
    src = """\
    function plain() { return 1 }
    const arrow = (x) => x + 1;
    export const exported = function () {};
    class Widget {
      render() { return null }
      handle = () => {}
    }
    const obj = { method() {}, prop: () => {} };
    [1, 2].map((x) => x * 2);
    """
    assert names("javascript", src) == [
        ("plain", "function", 1, 1),
        ("arrow", "function", 2, 2),
        ("exported", "function", 3, 3),
        ("Widget.render", "method", 5, 5),
        ("Widget.handle", "method", 6, 6),
        ("method", "function", 8, 8),
        ("prop", "function", 8, 8),
    ]


def test_typescript():
    src = """\
    export function f(a: number): number { return a }
    abstract class A {
      abstract g(): void;
      h(): string { return "" }
    }
    namespace NS { export function inner() {} }
    """
    assert names("typescript", src) == [
        ("f", "function", 1, 1),
        ("A.h", "method", 4, 4),
        ("NS.inner", "function", 6, 6),
    ]


def test_tsx():
    src = """\
    export const App = () => {
      return <div onClick={() => go()}>hi</div>;
    };
    """
    assert names("tsx", src) == [("App", "function", 1, 3)]


def test_go():
    src = """\
    package main

    func Hello() string { return "hi" }

    func (s *Server) Start() error {
        return nil
    }

    func (l List[T]) Len() int { return 0 }
    """
    assert names("go", src) == [
        ("Hello", "function", 3, 3),
        ("Server.Start", "method", 5, 7),
        ("List.Len", "method", 9, 9),
    ]


def test_rust():
    src = """\
    fn free() {}
    struct S;
    impl S {
        pub fn new() -> Self { S }
    }
    trait T { fn req(&self); fn provided(&self) {} }
    mod m { fn hidden() {} }
    """
    assert names("rust", src) == [
        ("free", "function", 1, 1),
        ("S.new", "method", 4, 4),
        ("T.provided", "method", 6, 6),
        ("m.hidden", "function", 7, 7),
    ]


def test_java():
    src = """\
    public class Svc {
        public Svc() {}
        void run() {
            System.out.println("x");
        }
        interface Cb { void call(); }
    }
    """
    assert names("java", src) == [
        ("Svc.Svc", "method", 2, 2),
        ("Svc.run", "method", 3, 5),
    ]


def test_c():
    src = """\
    static int add(int a, int b) { return a + b; }
    char *dup(const char *s) { return 0; }
    int decl_only(void);
    """
    assert names("c", src) == [
        ("add", "function", 1, 1),
        ("dup", "function", 2, 2),
    ]


def test_cpp():
    src = """\
    namespace ns {
    class K {
     public:
      int get() const { return 1; }
    };
    }
    int ns::K::other() { return 2; }
    template <typename T> T ident(T x) { return x; }
    """
    assert names("cpp", src) == [
        ("ns.K.get", "method", 4, 4),
        ("ns::K::other", "function", 7, 7),
        ("ident", "function", 8, 8),
    ]


def test_ruby():
    src = """\
    module M
      class C
        def hi
          puts "hi"
        end
        def self.build; end
      end
    end
    """
    assert names("ruby", src) == [
        ("M.C.hi", "method", 3, 5),
        ("M.C.self.build", "method", 6, 6),
    ]


@pytest.mark.parametrize("lang", ["python", "javascript", "go", "rust"])
def test_broken_source_does_not_crash(lang):
    extract_functions(lang, b"def (((( { fn func")
