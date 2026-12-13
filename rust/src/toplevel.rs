//! --top: report hits outside any function as the statement or member that contains them.
//! Mirrors `src/func_grep/toplevel.py`.
//!
//! A hit line maps to the child of the nearest "block" (module, class body, statement
//! block, ...) that contains it: a class attribute, a constant, an import, ... If that
//! child is a compound statement or class and the hit is on its header line(s), only the
//! header is reported, not the whole body.

use tree_sitter::{Node, Point, Tree};

use crate::extract::{COMMENT_TYPES, DOC_TYPES, doc_start, end_line, own_line};
use crate::lang::{self, CALL_TYPES, LangSpec, NAME_LIMIT, node_text, single_line};

const ASSIGN_TYPES: &[&str] = &["assignment", "assignment_expression", "augmented_assignment"];

pub struct Unit {
    pub start_line: usize, // 0-based, inclusive
    pub end_line: usize,
    pub node_type: String,
    pub name: String,
    pub qualname: String,
}

/// The unit containing line `row`; `col` is the line's first non-blank column.
pub fn unit_for_row(
    spec: &'static LangSpec,
    tree: &Tree,
    src: &[u8],
    row: usize,
    col: usize,
    doc: bool,
) -> Unit {
    let root = tree.root_node();
    let p = Point { row, column: col };
    let mut node = root.descendant_for_point_range(p, p);
    while let Some(n) = node {
        match n.parent() {
            Some(parent) if !spec.is_block(parent.kind()) => node = Some(parent),
            _ => break,
        }
    }
    let u = match node {
        Some(n) if n.parent().is_some() => n,
        // blank line past the end, or the root
        _ => {
            return Unit {
                start_line: row,
                end_line: row,
                node_type: root.kind().to_string(),
                name: "<line>".into(),
                qualname: "<line>".into(),
            };
        }
    };

    if COMMENT_TYPES.contains(&u.kind()) {
        let (start, end, after) = comment_run(u);
        return match after {
            // --doc: a comment block documents the item right below it.
            Some(item) if doc => {
                let last = header_end(spec, item).unwrap_or_else(|| end_line(item));
                make(spec, item, src, start, last, None)
            }
            _ => make(spec, u, src, start, end, Some("<comment>")),
        };
    }

    let start = if doc { doc_start(u) } else { u.start_position().row };
    match header_end(spec, u) {
        None => make(spec, u, src, start, end_line(u), None),
        Some(head) if row <= head => make(spec, u, src, start, head, None),
        // A line of u outside its header and its blocks, e.g. a closing "});".
        Some(_) => make(spec, u, src, row, row, None),
    }
}

/// Rows of the run of adjacent own-line comments around c, and the item directly below
/// the run (attributes skipped over), if any.
fn comment_run(c: Node) -> (usize, usize, Option<Node>) {
    let mut start = c.start_position().row;
    let mut end = end_line(c);
    let mut prev = c.prev_sibling();
    while let Some(p) = prev {
        if !(COMMENT_TYPES.contains(&p.kind()) && end_line(p) + 1 >= start && own_line(p)) {
            break;
        }
        start = p.start_position().row;
        prev = p.prev_sibling();
    }
    let mut next = c.next_sibling();
    while let Some(n) = next {
        if !(COMMENT_TYPES.contains(&n.kind()) && n.start_position().row <= end + 1 && own_line(n)) {
            break;
        }
        end = end_line(n);
        next = n.next_sibling();
    }
    let mut after = next;
    let mut last = end;
    while let Some(a) = after {
        if !(DOC_TYPES.contains(&a.kind()) && a.start_position().row <= last + 1) {
            break;
        }
        last = end_line(a);
        after = a.next_sibling();
    }
    let after = after.filter(|a| a.start_position().row <= last + 1 && a.is_named());
    (start, end, after)
}

/// Last header line of u if u contains a block (class/if/callback body), else None.
fn header_end(spec: &LangSpec, u: Node) -> Option<usize> {
    let mut stack: Vec<Node> = named_children(u).into_iter().rev().collect();
    while let Some(n) = stack.pop() {
        if spec.is_block(n.kind()) {
            let first = n.named_child(0)?;
            return Some(u.start_position().row.max(first.start_position().row.saturating_sub(1)));
        }
        stack.extend(named_children(n).into_iter().rev());
    }
    None
}

fn named_children(n: Node) -> Vec<Node> {
    let mut cursor = n.walk();
    n.named_children(&mut cursor).collect()
}

fn make(
    spec: &'static LangSpec,
    u: Node,
    src: &[u8],
    start: usize,
    end: usize,
    name: Option<&str>,
) -> Unit {
    let name = name.map(str::to_string).unwrap_or_else(|| unit_name(u, src));
    let mut parts = prefix(spec, u, src);
    parts.push(name.clone());
    Unit {
        start_line: start,
        end_line: end,
        node_type: u.kind().to_string(),
        name,
        qualname: parts.join("."),
    }
}

/// Names of the enclosing classes and callback calls, outermost first.
fn prefix(spec: &'static LangSpec, u: Node, src: &[u8]) -> Vec<String> {
    let mut parts = Vec::new();
    let mut a = u.parent();
    while let Some(n) = a {
        if spec.container(n.kind()).is_some() {
            if let Some(name) = lang::container_name(spec.name, n, src).filter(|s| !s.is_empty()) {
                parts.push(single_line(&name, NAME_LIMIT));
            }
        } else if CALL_TYPES.contains(&n.kind()) {
            parts.push(lang::call_label(n, src));
        }
        a = n.parent();
    }
    parts.reverse();
    parts
}

/// A short label for u: the first name found breadth-first, at most 3 levels down.
fn unit_name(u: Node, src: &[u8]) -> String {
    let mut level = vec![u];
    for _ in 0..3 {
        let mut next = Vec::new();
        for n in level {
            if let Some(label) = node_label(n, src) {
                return label;
            }
            next.extend(named_children(n));
        }
        level = next;
    }
    format!("<{}>", u.kind())
}

fn node_label(n: Node, src: &[u8]) -> Option<String> {
    if CALL_TYPES.contains(&n.kind()) {
        return Some(lang::call_label(n, src));
    }
    if n.kind() == "macro_invocation" {
        let m = node_text(n.child_by_field_name("macro"), src).filter(|s| !s.is_empty())?;
        return Some(single_line(&m, NAME_LIMIT) + "!");
    }
    let field = if ASSIGN_TYPES.contains(&n.kind()) {
        "left"
    } else if n.kind() == "init_declarator" {
        "declarator" // C/C++: int x = 1;
    } else {
        "name"
    };
    let t = node_text(n.child_by_field_name(field), src).filter(|s| !s.is_empty())?;
    Some(single_line(&t, NAME_LIMIT))
}
