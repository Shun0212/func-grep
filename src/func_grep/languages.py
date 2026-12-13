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
        ),
        LangSpec(
            "javascript",
            (".js", ".mjs", ".cjs", ".jsx"),
            "tree_sitter_javascript",
            function_types=_JS_FUNCS,
            container_types=_JS_CONTAINERS,
            wrapper_types=frozenset({"export_statement"}),
        ),
        LangSpec(
            "typescript",
            (".ts", ".mts", ".cts"),
            "tree_sitter_typescript",
            "language_typescript",
            function_types=_JS_FUNCS,
            container_types=_TS_CONTAINERS,
            wrapper_types=frozenset({"export_statement"}),
        ),
        LangSpec(
            "tsx",
            (".tsx",),
            "tree_sitter_typescript",
            "language_tsx",
            function_types=_JS_FUNCS,
            container_types=_TS_CONTAINERS,
            wrapper_types=frozenset({"export_statement"}),
        ),
        LangSpec(
            "go",
            (".go",),
            "tree_sitter_go",
            function_types=frozenset({"function_declaration", "method_declaration"}),
        ),
        LangSpec(
            "rust",
            (".rs",),
            "tree_sitter_rust",
            function_types=frozenset({"function_item"}),
            container_types={"impl_item": True, "trait_item": True, "mod_item": False},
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
        ),
        LangSpec(
            "c",
            (".c", ".h"),
            "tree_sitter_c",
            function_types=frozenset({"function_definition"}),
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
        ),
        LangSpec(
            "ruby",
            (".rb",),
            "tree_sitter_ruby",
            function_types=frozenset({"method", "singleton_method"}),
            container_types={"class": True, "module": False},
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


def container_name(lang: str, node: ts.Node) -> str | None:
    if lang == "rust" and node.type == "impl_item":
        return _text(node.child_by_field_name("type"))
    return _text(node.child_by_field_name("name"))

