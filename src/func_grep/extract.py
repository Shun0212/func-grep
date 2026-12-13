"""Turn a source file into a list of functions with their line spans."""

from __future__ import annotations

from dataclasses import dataclass

from .languages import (
    LANGUAGES,
    container_name,
    function_name,
    function_prefix,
    parser_for,
)


@dataclass(frozen=True)
class Function:
    name: str
    qualname: str
    kind: str  # "function" | "method"
    node_type: str
    start_line: int  # 0-based, inclusive
    end_line: int  # 0-based, inclusive

    def contains(self, other: "Function") -> bool:
        return (
            self.start_line <= other.start_line
            and other.end_line <= self.end_line
            and (self.start_line, self.end_line) != (other.start_line, other.end_line)
        )


def extract_functions(lang: str, source: bytes) -> list[Function]:
    spec = LANGUAGES[lang]
    tree = parser_for(lang).parse(source)

    out: list[Function] = []
    # (node, qualifier parts, inside a class-like container?)
    stack = [(tree.root_node, (), False)]
    while stack:
        node, quals, in_class = stack.pop()
        child_quals, child_in_class = quals, in_class

        if node.type in spec.function_types:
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
                        start_line=start_node.start_point[0],
                        end_line=_end_line(start_node),
                    )
                )
                child_quals, child_in_class = parts + (name,), False
        elif node.type in spec.container_types:
            name = container_name(lang, node)
            if name:
                child_quals = quals + (name,)
            child_in_class = spec.container_types[node.type]

        # Push in reverse so functions come out in source order.
        for child in reversed(node.named_children):
            stack.append((child, child_quals, child_in_class))

    out.sort(key=lambda f: (f.start_line, -f.end_line))
    return out


def _end_line(node) -> int:
    row, col = node.end_point
    # A node ending at column 0 actually ended on the previous line's newline.
    if col == 0 and row > node.start_point[0]:
        return row - 1
    return row
