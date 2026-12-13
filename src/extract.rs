//! Turn a source file into a list of functions with their line spans.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use tree_sitter::{Node, Parser, Tree};

use crate::lang::{self, LangSpec};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Function {
    pub name: String,
    pub qualname: String,
    pub kind: &'static str, // "function" | "method" | "callback" | "toplevel"
    pub node_type: String,
    pub start_line: usize, // 0-based, inclusive
    pub end_line: usize,   // 0-based, inclusive
}

impl Function {
    /// Strictly contains `other` (a different span inside this one).
    pub fn contains(&self, other: &Function) -> bool {
        self.start_line <= other.start_line
            && other.end_line <= self.end_line
            && (self.start_line, self.end_line) != (other.start_line, other.end_line)
    }
}

thread_local! {
    static PARSERS: RefCell<HashMap<&'static str, Parser>> = RefCell::new(HashMap::new());
}

/// Comments and attributes that document the item right below them (--doc).
pub const DOC_TYPES: &[&str] = &["comment", "line_comment", "block_comment", "attribute_item"];
pub const COMMENT_TYPES: &[&str] = &["comment", "line_comment", "block_comment"];

#[cfg(test)]
pub fn extract_functions(spec: &'static LangSpec, source: &[u8]) -> Vec<Function> {
    extract(spec, source, false, false).map(|(_, f)| f).unwrap_or_default()
}

/// Parse source and return (tree, functions).
///
/// doc: each function's span also covers the comments and attributes directly above it.
/// callbacks: anonymous functions passed to a call outside any named function are
/// reported too, named after the call: describe('api').it('works').
pub fn extract(
    spec: &'static LangSpec,
    source: &[u8],
    doc: bool,
    callbacks: bool,
) -> Option<(Tree, Vec<Function>)> {
    PARSERS.with(|cell| {
        let mut parsers = cell.borrow_mut();
        let parser = parsers.entry(spec.name).or_insert_with(|| {
            let mut p = Parser::new();
            p.set_language(&(spec.language)())
                .expect("grammar version incompatible with tree-sitter");
            p
        });
        let tree = parser.parse(source, None)?;
        let functions = walk(spec, tree.root_node(), source, doc, callbacks);
        Some((tree, functions))
    })
}

/// Qualifier path (`Outer.Inner`) as a shared linked list: cloning it for every syntax
/// node is a refcount bump instead of copying a Vec<String>.
struct QualNode {
    name: String,
    parent: Quals,
}
type Quals = Option<Rc<QualNode>>;

fn push(parent: &Quals, name: String) -> Quals {
    Some(Rc::new(QualNode { name, parent: parent.clone() }))
}

fn join(quals: &Quals) -> String {
    let mut parts = Vec::new();
    let mut cur = quals;
    while let Some(q) = cur {
        parts.push(q.name.as_str());
        cur = &q.parent;
    }
    parts.reverse();
    parts.join(".")
}

fn walk(spec: &'static LangSpec, root: Node, src: &[u8], doc: bool, callbacks: bool) -> Vec<Function> {
    let lang = spec.name;
    let mut out = Vec::new();
    // (node, qualifier parts, inside a class-like container?, inside a named function?)
    let mut stack: Vec<(Node, Quals, bool, bool)> = vec![(root, None, false, false)];
    let mut children: Vec<Node> = Vec::new();

    while let Some((node, quals, in_class, in_named)) = stack.pop() {
        let mut child_quals = quals.clone();
        let mut child_in_class = in_class;
        let mut child_in_named = in_named;
        let kind = node.kind();
        let call = if callbacks && !in_named && spec.is_callback(kind) {
            lang::callback_call(node)
        } else {
            None
        };

        if spec.is_function(kind)
            && (call.is_none()
                || lang::function_name(lang, node, src).is_some_and(|n| !n.is_empty()))
        {
            let mut name = lang::function_name(lang, node, src).filter(|n| !n.is_empty());
            // Skip declarations without a body (Java interface/abstract methods).
            if name.is_some() && lang == "java" && node.child_by_field_name("body").is_none() {
                name = None;
            }
            if let Some(name) = name {
                let prefix = lang::function_prefix(lang, node, src).filter(|p| !p.is_empty());
                let parts = match &prefix {
                    Some(p) => push(&quals, p.clone()),
                    None => quals.clone(),
                };
                let mut start_node = node;
                // Arrow functions etc.: span the whole `const f = () => ...` statement.
                if let Some(parent) = node.parent()
                    && parent.kind() == "variable_declarator"
                        && let Some(decl) = parent.parent()
                            && decl.named_child_count() == 1 {
                                start_node = decl;
                            }
                while let Some(parent) = start_node.parent() {
                    if !spec.is_wrapper(parent.kind()) {
                        break;
                    }
                    start_node = parent;
                }
                let is_method = in_class || prefix.is_some();
                let qual = push(&parts, name.clone());
                out.push(Function {
                    name,
                    qualname: join(&qual),
                    kind: if is_method { "method" } else { "function" },
                    node_type: kind.to_string(),
                    start_line: if doc { doc_start(start_node) } else { start_node.start_position().row },
                    end_line: end_line(start_node),
                });
                child_quals = qual;
                child_in_class = false;
                child_in_named = true;
            }
        } else if let Some(call) = call {
            let label = lang::call_label(call, src);
            let stmt = match call.parent() {
                Some(p) if p.kind() == "expression_statement" => p,
                _ => call,
            };
            let qual = push(&quals, label.clone());
            out.push(Function {
                name: label,
                qualname: join(&qual),
                kind: "callback",
                node_type: kind.to_string(),
                start_line: if doc { doc_start(stmt) } else { stmt.start_position().row },
                end_line: end_line(stmt),
            });
            child_quals = qual;
            child_in_class = false;
        } else if let Some(class_like) = spec.container(kind) {
            if let Some(name) = lang::container_name(lang, node, src).filter(|n| !n.is_empty()) {
                child_quals = push(&quals, name);
            }
            child_in_class = class_like;
        }

        // Push in reverse so functions come out in source order.
        let mut cursor = node.walk();
        children.clear();
        children.extend(node.named_children(&mut cursor));
        for &child in children.iter().rev() {
            stack.push((child, child_quals.clone(), child_in_class, child_in_named));
        }
    }

    out.sort_by_key(|f| (f.start_line, std::cmp::Reverse(f.end_line)));
    out
}

/// True if nothing before node shares its first line (not a trailing comment).
pub fn own_line(node: Node) -> bool {
    match node.prev_sibling() {
        None => true,
        Some(prev) => end_line(prev) < node.start_position().row,
    }
}

/// First line of the run of comments/attributes directly above node (no blank line in
/// between), or node's own first line if there are none.
pub fn doc_start(node: Node) -> usize {
    let mut start = node.start_position().row;
    let mut prev = node.prev_sibling();
    while let Some(p) = prev {
        if !(DOC_TYPES.contains(&p.kind()) && end_line(p) + 1 >= start && own_line(p)) {
            break;
        }
        start = p.start_position().row;
        prev = p.prev_sibling();
    }
    start
}

pub fn end_line(node: Node) -> usize {
    let end = node.end_position();
    // A node ending at column 0 actually ended on the previous line's newline.
    if end.column == 0 && end.row > node.start_position().row {
        end.row - 1
    } else {
        end.row
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    type Row = (String, &'static str, usize, usize);

    /// (qualname, kind, first line, last line), 1-based.
    fn names(lang: &str, src: &str) -> Vec<Row> {
        extract_functions(lang::by_name(lang).unwrap(), src.as_bytes())
            .into_iter()
            .map(|f| (f.qualname, f.kind, f.start_line + 1, f.end_line + 1))
            .collect()
    }

    fn rows(v: &[(&str, &'static str, usize, usize)]) -> Vec<Row> {
        v.iter().map(|(a, b, c, d)| (a.to_string(), *b, *c, *d)).collect()
    }

    #[test]
    fn python() {
        let src = "import os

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
";
        assert_eq!(
            names("python", src),
            rows(&[
                ("top", "function", 3, 7),
                ("top.inner", "function", 5, 6),
                ("Foo.bar", "method", 10, 11),
                ("Foo.baz", "method", 13, 14),
            ])
        );
    }

    #[test]
    fn javascript() {
        let src = "function plain() { return 1 }
const arrow = (x) => x + 1;
export const exported = function () {};
class Widget {
  render() { return null }
  handle = () => {}
}
const obj = { method() {}, prop: () => {} };
[1, 2].map((x) => x * 2);
";
        assert_eq!(
            names("javascript", src),
            rows(&[
                ("plain", "function", 1, 1),
                ("arrow", "function", 2, 2),
                ("exported", "function", 3, 3),
                ("Widget.render", "method", 5, 5),
                ("Widget.handle", "method", 6, 6),
                ("method", "function", 8, 8),
                ("prop", "function", 8, 8),
            ])
        );
    }

    #[test]
    fn typescript() {
        let src = "export function f(a: number): number { return a }
abstract class A {
  abstract g(): void;
  h(): string { return \"\" }
}
namespace NS { export function inner() {} }
";
        assert_eq!(
            names("typescript", src),
            rows(&[("f", "function", 1, 1), ("A.h", "method", 4, 4), ("NS.inner", "function", 6, 6)])
        );
    }

    #[test]
    fn tsx() {
        let src = "export const App = () => {
  return <div onClick={() => go()}>hi</div>;
};
";
        assert_eq!(names("tsx", src), rows(&[("App", "function", 1, 3)]));
    }

    #[test]
    fn go() {
        let src = "package main

func Hello() string { return \"hi\" }

func (s *Server) Start() error {
    return nil
}

func (l List[T]) Len() int { return 0 }
";
        assert_eq!(
            names("go", src),
            rows(&[
                ("Hello", "function", 3, 3),
                ("Server.Start", "method", 5, 7),
                ("List.Len", "method", 9, 9),
            ])
        );
    }

    #[test]
    fn rust() {
        let src = "fn free() {}
struct S;
impl S {
    pub fn new() -> Self { S }
}
trait T { fn req(&self); fn provided(&self) {} }
mod m { fn hidden() {} }
";
        assert_eq!(
            names("rust", src),
            rows(&[
                ("free", "function", 1, 1),
                ("S.new", "method", 4, 4),
                ("T.provided", "method", 6, 6),
                ("m.hidden", "function", 7, 7),
            ])
        );
    }

    #[test]
    fn java() {
        let src = "public class Svc {
    public Svc() {}
    void run() {
        System.out.println(\"x\");
    }
    interface Cb { void call(); }
}
";
        assert_eq!(
            names("java", src),
            rows(&[("Svc.Svc", "method", 2, 2), ("Svc.run", "method", 3, 5)])
        );
    }

    #[test]
    fn c() {
        let src = "static int add(int a, int b) { return a + b; }
char *dup(const char *s) { return 0; }
int decl_only(void);
";
        assert_eq!(names("c", src), rows(&[("add", "function", 1, 1), ("dup", "function", 2, 2)]));
    }

    #[test]
    fn cpp() {
        let src = "namespace ns {
class K {
 public:
  int get() const { return 1; }
};
}
int ns::K::other() { return 2; }
template <typename T> T ident(T x) { return x; }
";
        assert_eq!(
            names("cpp", src),
            rows(&[
                ("ns.K.get", "method", 4, 4),
                ("ns::K::other", "function", 7, 7),
                ("ident", "function", 8, 8),
            ])
        );
    }

    #[test]
    fn ruby() {
        let src = "module M
  class C
    def hi
      puts \"hi\"
    end
    def self.build; end
  end
end
";
        assert_eq!(
            names("ruby", src),
            rows(&[("M.C.hi", "method", 3, 5), ("M.C.self.build", "method", 6, 6)])
        );
    }

    #[test]
    fn broken_source_does_not_crash() {
        for l in ["python", "javascript", "go", "rust"] {
            names(l, "def (((( { fn func");
        }
    }
}
