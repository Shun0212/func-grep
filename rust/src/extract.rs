//! Turn a source file into a list of functions with their line spans.
//! Mirrors `src/func_grep/extract.py`.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use tree_sitter::{Node, Parser};

use crate::lang::{self, LangSpec};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Function {
    pub name: String,
    pub qualname: String,
    pub kind: &'static str, // "function" | "method"
    pub node_type: &'static str,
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

pub fn extract_functions(spec: &'static LangSpec, source: &[u8]) -> Vec<Function> {
    PARSERS.with(|cell| {
        let mut parsers = cell.borrow_mut();
        let parser = parsers.entry(spec.name).or_insert_with(|| {
            let mut p = Parser::new();
            p.set_language(&(spec.language)())
                .expect("grammar version incompatible with tree-sitter");
            p
        });
        match parser.parse(source, None) {
            Some(tree) => walk(spec, tree.root_node(), source),
            None => Vec::new(),
        }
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

fn walk(spec: &'static LangSpec, root: Node, src: &[u8]) -> Vec<Function> {
    let lang = spec.name;
    let mut out = Vec::new();
    // (node, qualifier parts, inside a class-like container?)
    let mut stack: Vec<(Node, Quals, bool)> = vec![(root, None, false)];
    let mut children: Vec<Node> = Vec::new();

    while let Some((node, quals, in_class)) = stack.pop() {
        let mut child_quals = quals.clone();
        let mut child_in_class = in_class;
        let kind = node.kind();

        if spec.is_function(kind) {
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
                    // The spec's own &'static copy of the node type.
                    node_type: spec.function_types.iter().find(|t| **t == kind).unwrap(),
                    start_line: start_node.start_position().row,
                    end_line: end_line(start_node),
                });
                child_quals = qual;
                child_in_class = false;
            }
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
            stack.push((child, child_quals.clone(), child_in_class));
        }
    }

    out.sort_by_key(|f| (f.start_line, std::cmp::Reverse(f.end_line)));
    out
}

fn end_line(node: Node) -> usize {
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

    fn names(lang: &str, src: &str) -> Vec<(String, &'static str, usize, usize)> {
        extract_functions(lang::by_name(lang).unwrap(), src.as_bytes())
            .into_iter()
            .map(|f| (f.qualname, f.kind, f.start_line + 1, f.end_line + 1))
            .collect()
    }

    fn q(v: &[(&str, &'static str, usize, usize)]) -> Vec<(String, &'static str, usize, usize)> {
        v.iter().map(|(a, b, c, d)| (a.to_string(), *b, *c, *d)).collect()
    }

    #[test]
    fn python() {
        let src = "import os\n\n@decorator\ndef top(a):\n    def inner():\n        return a\n    return inner\n\nclass Foo:\n    def bar(self):\n        pass\n";
        assert_eq!(
            names("python", src),
            q(&[
                ("top", "function", 3, 7),
                ("top.inner", "function", 5, 6),
                ("Foo.bar", "method", 10, 11),
            ])
        );
    }

    #[test]
    fn go_receivers() {
        let src = "package main\nfunc (s *Server) Start() error {\n\treturn nil\n}\nfunc (l List[T]) Len() int { return 0 }\n";
        assert_eq!(
            names("go", src),
            q(&[("Server.Start", "method", 2, 4), ("List.Len", "method", 5, 5)])
        );
    }

    #[test]
    fn javascript_named_arrows_only() {
        let src = "const arrow = (x) => x + 1;\n[1].map((x) => x);\nclass W { handle = () => {} }\n";
        assert_eq!(
            names("javascript", src),
            q(&[("arrow", "function", 1, 1), ("W.handle", "method", 3, 3)])
        );
    }

    #[test]
    fn broken_source_does_not_crash() {
        for l in ["python", "javascript", "go", "rust"] {
            names(l, "def (((( { fn func");
        }
    }
}
