//! Per-language knowledge: file extensions, grammars, and which syntax nodes are functions.
//! Mirrors `src/func_grep/languages.py`.

use std::path::Path;

use tree_sitter::{Language, Node};

pub struct LangSpec {
    pub name: &'static str,
    pub extensions: &'static [&'static str],
    pub language: fn() -> Language,
    /// Node types that are functions (only reported when a name can be found).
    pub function_types: &'static [&'static str],
    /// Node types that give their name to the functions inside them, and whether they
    /// are class-like (functions inside are "methods").
    pub container_types: &'static [(&'static str, bool)],
    /// Parent node types whose span is included in the function's span
    /// (decorators, `export`, ...).
    pub wrapper_types: &'static [&'static str],
    /// Node types whose children are separate statements/members (module, class body,
    /// statement block). --top reports a hit outside functions as the child of the
    /// nearest one of these that contains it.
    pub block_types: &'static [&'static str],
    /// Anonymous function nodes that --top reports as callbacks when passed to a call
    /// outside any named function: it("...", () => {...}), t.Run("...", func...).
    pub callback_types: &'static [&'static str],
}

impl LangSpec {
    pub fn is_function(&self, kind: &str) -> bool {
        self.function_types.contains(&kind)
    }

    pub fn container(&self, kind: &str) -> Option<bool> {
        self.container_types
            .iter()
            .find(|(k, _)| *k == kind)
            .map(|(_, class_like)| *class_like)
    }

    pub fn is_wrapper(&self, kind: &str) -> bool {
        self.wrapper_types.contains(&kind)
    }

    pub fn is_block(&self, kind: &str) -> bool {
        self.block_types.contains(&kind)
    }

    pub fn is_callback(&self, kind: &str) -> bool {
        self.callback_types.contains(&kind)
    }
}

const JS_FUNCS: &[&str] = &[
    "function_declaration",
    "generator_function_declaration",
    "method_definition",
    "arrow_function",
    "function_expression",
    "function", // older grammars
    "generator_function",
];
const JS_CONTAINERS: &[(&str, bool)] = &[
    ("class_declaration", true),
    ("class", true),
    ("abstract_class_declaration", true),
];
const TS_CONTAINERS: &[(&str, bool)] = &[
    ("class_declaration", true),
    ("class", true),
    ("abstract_class_declaration", true),
    ("internal_module", false),
    ("module", false),
];
const EXPORT: &[&str] = &["export_statement"];
const JS_BLOCKS: &[&str] = &["program", "statement_block", "class_body"];
const JS_CALLBACKS: &[&str] =
    &["arrow_function", "function_expression", "function", "generator_function"];

pub static LANGUAGES: &[LangSpec] = &[
    LangSpec {
        name: "python",
        extensions: &["py", "pyi"],
        language: || tree_sitter_python::LANGUAGE.into(),
        function_types: &["function_definition"],
        container_types: &[("class_definition", true)],
        wrapper_types: &["decorated_definition"],
        block_types: &["module", "block"],
        callback_types: &[],
    },
    LangSpec {
        name: "javascript",
        extensions: &["js", "mjs", "cjs", "jsx"],
        language: || tree_sitter_javascript::LANGUAGE.into(),
        function_types: JS_FUNCS,
        container_types: JS_CONTAINERS,
        wrapper_types: EXPORT,
        block_types: JS_BLOCKS,
        callback_types: JS_CALLBACKS,
    },
    LangSpec {
        name: "typescript",
        extensions: &["ts", "mts", "cts"],
        language: || tree_sitter_typescript::LANGUAGE_TYPESCRIPT.into(),
        function_types: JS_FUNCS,
        container_types: TS_CONTAINERS,
        wrapper_types: EXPORT,
        block_types: JS_BLOCKS,
        callback_types: JS_CALLBACKS,
    },
    LangSpec {
        name: "tsx",
        extensions: &["tsx"],
        language: || tree_sitter_typescript::LANGUAGE_TSX.into(),
        function_types: JS_FUNCS,
        container_types: TS_CONTAINERS,
        wrapper_types: EXPORT,
        block_types: JS_BLOCKS,
        callback_types: JS_CALLBACKS,
    },
    LangSpec {
        name: "go",
        extensions: &["go"],
        language: || tree_sitter_go::LANGUAGE.into(),
        function_types: &["function_declaration", "method_declaration"],
        container_types: &[],
        wrapper_types: &[],
        block_types: &["source_file", "block", "statement_list"],
        callback_types: &["func_literal"],
    },
    LangSpec {
        name: "rust",
        extensions: &["rs"],
        language: || tree_sitter_rust::LANGUAGE.into(),
        function_types: &["function_item"],
        container_types: &[("impl_item", true), ("trait_item", true), ("mod_item", false)],
        wrapper_types: &[],
        block_types: &["source_file", "declaration_list", "block"],
        callback_types: &["closure_expression"],
    },
    LangSpec {
        name: "java",
        extensions: &["java"],
        language: || tree_sitter_java::LANGUAGE.into(),
        function_types: &["method_declaration", "constructor_declaration"],
        container_types: &[
            ("class_declaration", true),
            ("interface_declaration", true),
            ("enum_declaration", true),
            ("record_declaration", true),
        ],
        wrapper_types: &[],
        block_types: &["program", "class_body", "interface_body", "block"],
        callback_types: &["lambda_expression"],
    },
    LangSpec {
        name: "c",
        extensions: &["c", "h"],
        language: || tree_sitter_c::LANGUAGE.into(),
        function_types: &["function_definition"],
        container_types: &[],
        wrapper_types: &[],
        block_types: &["translation_unit", "compound_statement"],
        callback_types: &[],
    },
    LangSpec {
        name: "cpp",
        extensions: &["cc", "cpp", "cxx", "hpp", "hh", "hxx"],
        language: || tree_sitter_cpp::LANGUAGE.into(),
        function_types: &["function_definition"],
        container_types: &[
            ("class_specifier", true),
            ("struct_specifier", true),
            ("namespace_definition", false),
        ],
        wrapper_types: &["template_declaration"],
        block_types: &["translation_unit", "compound_statement", "field_declaration_list", "declaration_list"],
        callback_types: &["lambda_expression"],
    },
    LangSpec {
        name: "ruby",
        extensions: &["rb"],
        language: || tree_sitter_ruby::LANGUAGE.into(),
        function_types: &["method", "singleton_method"],
        container_types: &[("class", true), ("module", false)],
        wrapper_types: &[],
        block_types: &["program", "body_statement"],
        callback_types: &["do_block", "block"],
    },
];

pub fn by_name(name: &str) -> Option<&'static LangSpec> {
    LANGUAGES.iter().find(|s| s.name == name)
}

pub fn spec_for_path(path: &Path) -> Option<&'static LangSpec> {
    let ext = path.extension()?.to_str()?.to_lowercase();
    LANGUAGES.iter().find(|s| s.extensions.contains(&ext.as_str()))
}

// ---------------------------------------------------------------------------
// Name extraction
// ---------------------------------------------------------------------------

fn text(node: Option<Node>, src: &[u8]) -> Option<String> {
    let node = node?;
    Some(String::from_utf8_lossy(&src[node.byte_range()]).into_owned())
}

/// Name of a JS/TS function. Anonymous functions get a name from what they are assigned to.
fn js_function_name(node: Node, src: &[u8]) -> Option<String> {
    if let Some(own) = node.child_by_field_name("name") {
        return text(Some(own), src);
    }
    let parent = node.parent()?;
    match parent.kind() {
        "variable_declarator" => text(parent.child_by_field_name("name"), src),
        "pair" => text(parent.child_by_field_name("key"), src),
        "assignment_expression" => text(parent.child_by_field_name("left"), src),
        "public_field_definition" | "field_definition" => text(
            parent
                .child_by_field_name("name")
                .or_else(|| parent.child_by_field_name("property")),
            src,
        ),
        _ => None,
    }
}

fn c_declarator_name(node: Node, src: &[u8]) -> Option<String> {
    let mut decl = node.child_by_field_name("declarator");
    while let Some(d) = decl {
        if d.kind() == "function_declarator" {
            return text(d.child_by_field_name("declarator"), src);
        }
        decl = d.child_by_field_name("declarator");
    }
    None
}

fn go_receiver_type(node: Node, src: &[u8]) -> Option<String> {
    let receiver = node.child_by_field_name("receiver")?;
    let mut cursor = receiver.walk();
    for param in receiver.named_children(&mut cursor) {
        if param.kind() == "parameter_declaration"
            && let Some(name) = text(param.child_by_field_name("type"), src)
                && !name.is_empty() {
                    let name = name.trim_start_matches('*');
                    // drop generic params
                    return Some(name.split('[').next().unwrap_or(name).to_string());
                }
    }
    None
}

pub fn function_name(lang: &str, node: Node, src: &[u8]) -> Option<String> {
    match lang {
        "javascript" | "typescript" | "tsx" => js_function_name(node, src),
        "c" | "cpp" => c_declarator_name(node, src),
        _ => {
            let name = text(node.child_by_field_name("name"), src)?;
            if lang == "ruby" && node.kind() == "singleton_method" && !name.is_empty() {
                let obj = text(node.child_by_field_name("object"), src)
                    .filter(|s| !s.is_empty())
                    .unwrap_or_else(|| "self".to_string());
                return Some(format!("{obj}.{name}"));
            }
            Some(name)
        }
    }
}

/// Extra qualifier that comes from the function node itself (Go method receivers).
pub fn function_prefix(lang: &str, node: Node, src: &[u8]) -> Option<String> {
    if lang == "go" && node.kind() == "method_declaration" {
        return go_receiver_type(node, src);
    }
    None
}

pub fn container_name(lang: &str, node: Node, src: &[u8]) -> Option<String> {
    if lang == "rust" && node.kind() == "impl_item" {
        return text(node.child_by_field_name("type"), src);
    }
    text(node.child_by_field_name("name"), src)
}

// ---------------------------------------------------------------------------
// Callback names (--top)
// ---------------------------------------------------------------------------

pub const CALL_TYPES: &[&str] = &["call_expression", "call", "method_invocation"];
pub const NAME_LIMIT: usize = 60;
const ARG_LIMIT: usize = 40;

/// The call that `node` (an anonymous function) is passed to, if any.
pub fn callback_call(node: Node) -> Option<Node> {
    let parent = node.parent()?;
    if CALL_TYPES.contains(&parent.kind()) {
        return Some(parent); // Ruby: it "..." do ... end
    }
    if matches!(parent.kind(), "arguments" | "argument_list") {
        let call = parent.parent()?;
        if CALL_TYPES.contains(&call.kind()) {
            return Some(call);
        }
    }
    None
}

/// describe('static api'), t.Run("ok"), it "works": callee plus a string first argument.
pub fn call_label(call: Node, src: &[u8]) -> String {
    let func = ["function", "method", "name"]
        .iter()
        .find_map(|f| text(call.child_by_field_name(f), src).filter(|t| !t.is_empty()))
        .unwrap_or_else(|| call.kind().to_string());
    let func = single_line(&func, NAME_LIMIT);
    let mut arg = String::new();
    if let Some(args) = call.child_by_field_name("arguments")
        && let Some(first) = args.named_child(0)
        && first.kind().contains("string")
    {
        arg = single_line(&text(Some(first), src).unwrap_or_default(), ARG_LIMIT);
    }
    format!("{func}({arg})")
}

/// Collapse whitespace runs to one space and cut to `limit` characters (adding "…").
pub fn single_line(s: &str, limit: usize) -> String {
    let s = s.split_whitespace().collect::<Vec<_>>().join(" ");
    if s.chars().count() <= limit {
        s
    } else {
        s.chars().take(limit).collect::<String>() + "…"
    }
}

pub fn node_text(node: Option<Node>, src: &[u8]) -> Option<String> {
    text(node, src)
}
