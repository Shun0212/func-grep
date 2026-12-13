"""Per-language knowledge: file extensions, grammars, and which syntax nodes are functions."""

from __future__ import annotations

import importlib
from dataclasses import dataclass, field
from functools import lru_cache
from pathlib import Path

import tree_sitter as ts


@dataclass(frozen=True)
class LangSpec:
    name: str
    extensions: tuple[str, ...]
    module: str
    loader_attr: str = "language"
    # Node types that are functions (only reported when a name can be found).
    function_types: frozenset[str] = frozenset()
    # Node types that give their name to the functions inside them.
    # Value: True if it is class-like (functions inside are "methods").
    container_types: dict[str, bool] = field(default_factory=dict)
    # Parent node types whose span should be included in the function's span
    # (decorators, `export`, ...).
    wrapper_types: frozenset[str] = frozenset()
    # Node types whose children are separate statements/members (module, class body,
    # statement block). --top reports a hit outside functions as the child of the
    # nearest one of these that contains it.
    block_types: frozenset[str] = frozenset()
    # Anonymous function nodes that --top reports as callbacks when passed to a call
    # outside any named function: it("...", () => {...}), t.Run("...", func...).
    callback_types: frozenset[str] = frozenset()

    def load(self) -> ts.Language:
        mod = importlib.import_module(self.module)
        return ts.Language(getattr(mod, self.loader_attr)())


_JS_FUNCS = frozenset(
    {
        "function_declaration",
        "generator_function_declaration",
        "method_definition",
        "arrow_function",
        "function_expression",
        "function",  # older grammars
        "generator_function",
    }
)
_JS_CONTAINERS = {
    "class_declaration": True,
    "class": True,
    "abstract_class_declaration": True,
}
_TS_CONTAINERS = {**_JS_CONTAINERS, "internal_module": False, "module": False}

LANGUAGES: dict[str, LangSpec] = {
    spec.name: spec
    for spec in [
        LangSpec(
            "python",
            (".py", ".pyi"),
            "tree_sitter_python",
            function_types=frozenset({"function_definition"}),
            container_types={"class_definition": True},
            wrapper_types=frozenset({"decorated_definition"}),
            block_types=frozenset({"module", "block"}),
        ),
        LangSpec(
            "javascript",
            (".js", ".mjs", ".cjs", ".jsx"),
            "tree_sitter_javascript",
            function_types=_JS_FUNCS,
            container_types=_JS_CONTAINERS,
            wrapper_types=frozenset({"export_statement"}),
            block_types=frozenset({"program", "statement_block", "class_body"}),
            callback_types=frozenset({"arrow_function", "function_expression", "function", "generator_function"}),
        ),
        LangSpec(
            "typescript",
            (".ts", ".mts", ".cts"),
            "tree_sitter_typescript",
            "language_typescript",
            function_types=_JS_FUNCS,
            container_types=_TS_CONTAINERS,
            wrapper_types=frozenset({"export_statement"}),
            block_types=frozenset({"program", "statement_block", "class_body"}),
            callback_types=frozenset({"arrow_function", "function_expression", "function", "generator_function"}),
        ),
        LangSpec(
            "tsx",
            (".tsx",),
            "tree_sitter_typescript",
            "language_tsx",
            function_types=_JS_FUNCS,
            container_types=_TS_CONTAINERS,
            wrapper_types=frozenset({"export_statement"}),
            block_types=frozenset({"program", "statement_block", "class_body"}),
            callback_types=frozenset({"arrow_function", "function_expression", "function", "generator_function"}),
        ),
        LangSpec(
            "go",
            (".go",),
            "tree_sitter_go",
            function_types=frozenset({"function_declaration", "method_declaration"}),
            block_types=frozenset({"source_file", "block", "statement_list"}),
            callback_types=frozenset({"func_literal"}),
        ),
        LangSpec(
            "rust",
            (".rs",),
            "tree_sitter_rust",
            function_types=frozenset({"function_item"}),
            container_types={"impl_item": True, "trait_item": True, "mod_item": False},
            block_types=frozenset({"source_file", "declaration_list", "block"}),
            callback_types=frozenset({"closure_expression"}),
        ),
        LangSpec(
            "java",
            (".java",),
            "tree_sitter_java",
            function_types=frozenset({"method_declaration", "constructor_declaration"}),
            container_types={
                "class_declaration": True,
                "interface_declaration": True,
                "enum_declaration": True,
                "record_declaration": True,
            },
            block_types=frozenset({"program", "class_body", "interface_body", "block"}),
            callback_types=frozenset({"lambda_expression"}),
        ),
        LangSpec(
            "c",
            (".c", ".h"),
            "tree_sitter_c",
            function_types=frozenset({"function_definition"}),
            block_types=frozenset({"translation_unit", "compound_statement"}),
        ),
        LangSpec(
            "cpp",
            (".cc", ".cpp", ".cxx", ".hpp", ".hh", ".hxx"),
            "tree_sitter_cpp",
            function_types=frozenset({"function_definition"}),
            container_types={
                "class_specifier": True,
                "struct_specifier": True,
                "namespace_definition": False,
            },
            wrapper_types=frozenset({"template_declaration"}),
            block_types=frozenset({"translation_unit", "compound_statement", "field_declaration_list", "declaration_list"}),
            callback_types=frozenset({"lambda_expression"}),
        ),
        LangSpec(
            "ruby",
            (".rb",),
            "tree_sitter_ruby",
            function_types=frozenset({"method", "singleton_method"}),
            container_types={"class": True, "module": False},
            block_types=frozenset({"program", "body_statement"}),
            callback_types=frozenset({"do_block", "block"}),
        ),
    ]
}

_BY_EXT: dict[str, LangSpec] = {
    ext: spec for spec in LANGUAGES.values() for ext in spec.extensions
}


def spec_for_path(path: Path) -> LangSpec | None:
    return _BY_EXT.get(path.suffix.lower())


@lru_cache(maxsize=None)
def parser_for(lang: str) -> ts.Parser:
    return ts.Parser(LANGUAGES[lang].load())


# ---------------------------------------------------------------------------
# Name extraction
# ---------------------------------------------------------------------------


def _text(node: ts.Node | None) -> str | None:
    if node is None or node.text is None:
        return None
    return node.text.decode("utf-8", errors="replace")


def _js_function_name(node: ts.Node) -> str | None:
    """Name of a JS/TS function. Anonymous functions get a name from what they are assigned to."""
    own = node.child_by_field_name("name")
    if own is not None:
        return _text(own)
    parent = node.parent
    if parent is None:
        return None
    if parent.type == "variable_declarator":
        return _text(parent.child_by_field_name("name"))
    if parent.type == "pair":
        return _text(parent.child_by_field_name("key"))
    if parent.type == "assignment_expression":
        return _text(parent.child_by_field_name("left"))
    if parent.type in ("public_field_definition", "field_definition"):
        return _text(
            parent.child_by_field_name("name") or parent.child_by_field_name("property")
        )
    return None


def _c_declarator_name(node: ts.Node) -> str | None:
    decl = node.child_by_field_name("declarator")
    while decl is not None:
        if decl.type == "function_declarator":
            return _text(decl.child_by_field_name("declarator"))
        decl = decl.child_by_field_name("declarator")
    return None


def _go_receiver_type(node: ts.Node) -> str | None:
    receiver = node.child_by_field_name("receiver")
    if receiver is None:
        return None
    for param in receiver.named_children:
        if param.type == "parameter_declaration":
            t = param.child_by_field_name("type")
            name = _text(t)
            if name:
                name = name.lstrip("*")
                return name.split("[", 1)[0]  # drop generic params
    return None


def function_name(lang: str, node: ts.Node) -> str | None:
    if lang in ("javascript", "typescript", "tsx"):
        return _js_function_name(node)
    if lang in ("c", "cpp"):
        return _c_declarator_name(node)
    name = _text(node.child_by_field_name("name"))
    if name and lang == "ruby" and node.type == "singleton_method":
        obj = _text(node.child_by_field_name("object")) or "self"
        return f"{obj}.{name}"
    return name


def function_prefix(lang: str, node: ts.Node) -> str | None:
    """Extra qualifier that comes from the function node itself (Go method receivers)."""
    if lang == "go" and node.type == "method_declaration":
        return _go_receiver_type(node)
    return None


CALL_TYPES = frozenset({"call_expression", "call", "method_invocation"})
NAME_LIMIT = 60
ARG_LIMIT = 40


def callback_call(node: ts.Node) -> ts.Node | None:
    """The call that `node` (an anonymous function) is passed to, if any."""
    parent = node.parent
    if parent is None:
        return None
    if parent.type in CALL_TYPES:  # Ruby: it "..." do ... end
        return parent
    if parent.type in ("arguments", "argument_list"):
        call = parent.parent
        if call is not None and call.type in CALL_TYPES:
            return call
    return None


def call_label(call: ts.Node) -> str:
    """describe('static api'), t.Run("ok"), it "works": callee plus a string first argument."""
    fn = None
    for field in ("function", "method", "name"):
        fn = _text(call.child_by_field_name(field))
        if fn:
            break
    fn = single_line(fn or call.type, NAME_LIMIT)
    args = call.child_by_field_name("arguments")
    arg = ""
    if args is not None and args.named_child_count:
        first = args.named_children[0]
        if "string" in first.type:
            arg = single_line(_text(first) or "", ARG_LIMIT)
    return f"{fn}({arg})"


def single_line(s: str, limit: int) -> str:
    s = " ".join(s.split())
    return s if len(s) <= limit else s[:limit] + "…"


def node_text(node: ts.Node | None) -> str | None:
    return _text(node)


def container_name(lang: str, node: ts.Node) -> str | None:
    if lang == "rust" and node.type == "impl_item":
        return _text(node.child_by_field_name("type"))
    return _text(node.child_by_field_name("name"))

