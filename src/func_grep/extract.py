"""Turn a source file into a list of functions with their line spans."""

from __future__ import annotations

from dataclasses import dataclass

from .languages import (
    LANGUAGES,
    call_label,
    callback_call,
    container_name,
    function_name,
    function_prefix,
    parser_for,
)


@dataclass(frozen=True)
class Function:
    name: str
    qualname: str
    kind: str  # "function" | "method" | "callback" | "toplevel"
    node_type: str
    start_line: int  # 0-based, inclusive
    end_line: int  # 0-based, inclusive

    def contains(self, other: "Function") -> bool:
        return (
            self.start_line <= other.start_line
            and other.end_line <= self.end_line
            and (self.start_line, self.end_line) != (other.start_line, other.end_line)
        )


# Comments and attributes that document the item right below them (--doc).
DOC_TYPES = frozenset({"comment", "line_comment", "block_comment", "attribute_item"})
COMMENT_TYPES = frozenset({"comment", "line_comment", "block_comment"})


def extract_functions(
    lang: str, source: bytes, doc: bool = False, callbacks: bool = False
) -> list[Function]:
    return extract(lang, source, doc, callbacks)[1]


def extract(lang: str, source: bytes, doc: bool = False, callbacks: bool = False):
    """Parse source and return (tree, functions).

    doc: each function's span also covers the comments and attributes directly above it.
    callbacks: anonymous functions passed to a call outside any named function are
    reported too, named after the call: describe('api').it('works').
    """
    spec = LANGUAGES[lang]
    tree = parser_for(lang).parse(source)

    out: list[Function] = []
    # (node, qualifier parts, inside a class-like container?, inside a named function?)
    stack = [(tree.root_node, (), False, False)]
    while stack:
        node, quals, in_class, in_named = stack.pop()
        child_quals, child_in_class, child_in_named = quals, in_class, in_named
        call = None
        if callbacks and not in_named and node.type in spec.callback_types:
            call = callback_call(node)

        if node.type in spec.function_types and (call is None or function_name(lang, node)):
            name = function_name(lang, node)
            # Skip declarations without a body (Java interface/abstract methods).
            if name and lang == "java" and node.child_by_field_name("body") is None:
                name = None
            if name:
                prefix = function_prefix(lang, node)
                parts = quals + ((prefix,) if prefix else ())
                start_node = node
                # Arrow functions etc.: span the whole `const f = () => ...` statement.
                if node.parent is not None and node.parent.type == "variable_declarator":
                    decl = node.parent.parent
                    if decl is not None and len(decl.named_children) == 1:
                        start_node = decl
                while (
                    start_node.parent is not None
                    and start_node.parent.type in spec.wrapper_types
                ):
                    start_node = start_node.parent
                is_method = in_class or prefix is not None
                out.append(
                    Function(
                        name=name,
                        qualname=".".join(parts + (name,)),
                        kind="method" if is_method else "function",
                        node_type=node.type,
                        start_line=doc_start(start_node) if doc else start_node.start_point[0],
                        end_line=end_line(start_node),
                    )
                )
                child_quals, child_in_class, child_in_named = parts + (name,), False, True
        elif call is not None:
            label = call_label(call)
            stmt = call
            if call.parent is not None and call.parent.type == "expression_statement":
                stmt = call.parent
            out.append(
                Function(
                    name=label,
                    qualname=".".join(quals + (label,)),
                    kind="callback",
                    node_type=node.type,
                    start_line=doc_start(stmt) if doc else stmt.start_point[0],
                    end_line=end_line(stmt),
                )
            )
            child_quals, child_in_class = quals + (label,), False
        elif node.type in spec.container_types:
            name = container_name(lang, node)
            if name:
                child_quals = quals + (name,)
            child_in_class = spec.container_types[node.type]

        # Push in reverse so functions come out in source order.
        for child in reversed(node.named_children):
            stack.append((child, child_quals, child_in_class, child_in_named))

    out.sort(key=lambda f: (f.start_line, -f.end_line))
    return tree, out


def own_line(node) -> bool:
    """True if nothing before node shares its first line (not a trailing comment)."""
    prev = node.prev_sibling
    return prev is None or end_line(prev) < node.start_point[0]


def doc_start(node) -> int:
    """First line of the run of comments/attributes directly above node (no blank line
    in between), or node's own first line if there are none."""
    start = node.start_point[0]
    prev = node.prev_sibling
    while (
        prev is not None
        and prev.type in DOC_TYPES
        and end_line(prev) >= start - 1
        and own_line(prev)
    ):
        start = prev.start_point[0]
        prev = prev.prev_sibling
    return start


def end_line(node) -> int:
    row, col = node.end_point
    # A node ending at column 0 actually ended on the previous line's newline.
    if col == 0 and row > node.start_point[0]:
        return row - 1
    return row
