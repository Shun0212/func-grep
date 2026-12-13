"""--top: report hits outside any function as the statement or member that contains them.

A hit line maps to the child of the nearest "block" (module, class body, statement block,
...) that contains it: a class attribute, a constant, an import, or a statement inside an
anonymous callback such as `it("...", () => { ... })`. If that child is a compound
statement or class and the hit is on its header line(s), only the header is reported, not
the whole body.
"""

from __future__ import annotations

from dataclasses import dataclass

from .extract import COMMENT_TYPES, DOC_TYPES, doc_start, end_line, own_line
from .languages import (
    CALL_TYPES,
    LANGUAGES,
    NAME_LIMIT,
    call_label as _call_label,
    container_name,
    node_text,
    single_line,
)

ASSIGN_TYPES = frozenset({"assignment", "assignment_expression", "augmented_assignment"})


@dataclass(frozen=True)
class Unit:
    start_line: int  # 0-based, inclusive
    end_line: int
    node_type: str
    name: str
    qualname: str


def unit_for_row(lang: str, tree, row: int, col: int, doc: bool) -> Unit:
    """The unit containing line `row`; `col` is the line's first non-blank column."""
    spec = LANGUAGES[lang]
    node = tree.root_node.descendant_for_point_range((row, col), (row, col))
    while node is not None and node.parent is not None and node.parent.type not in spec.block_types:
        node = node.parent
    if node is None or node.parent is None:  # blank line past the end, or the root
        return Unit(row, row, tree.root_node.type, "<line>", "<line>")

    u = node
    if u.type in COMMENT_TYPES:
        start, end, after = _comment_run(u)
        if not (doc and after is not None):
            return _make(lang, u, start, end, "<comment>")
        # --doc: a comment block documents the item right below it.
        u = after
        head = _header_end(spec, u)
        return _make(lang, u, start, end_line(u) if head is None else head)

    start = doc_start(u) if doc else u.start_point[0]
    head = _header_end(spec, u)
    if head is None:
        return _make(lang, u, start, end_line(u))
    if row <= head:
        return _make(lang, u, start, head)
    # A line of u outside its header and its blocks, e.g. a closing "});".
    return _make(lang, u, row, row)


def _comment_run(c):
    """Rows of the run of adjacent own-line comments around c, and the item directly
    below the run (attributes skipped over), if any."""
    start, end = c.start_point[0], end_line(c)
    prev = c.prev_sibling
    while (
        prev is not None
        and prev.type in COMMENT_TYPES
        and end_line(prev) >= start - 1
        and own_line(prev)
    ):
        start = prev.start_point[0]
        prev = prev.prev_sibling
    nxt = c.next_sibling
    while (
        nxt is not None
        and nxt.type in COMMENT_TYPES
        and nxt.start_point[0] <= end + 1
        and own_line(nxt)
    ):
        end = end_line(nxt)
        nxt = nxt.next_sibling
    after = nxt
    last = end
    while after is not None and after.type in DOC_TYPES and after.start_point[0] <= last + 1:
        last = end_line(after)
        after = after.next_sibling
    if after is None or after.start_point[0] > last + 1 or not after.is_named:
        after = None
    return start, end, after


def _header_end(spec, u) -> int | None:
    """Last header line of u if u contains a block (class/if/callback body), else None."""
    stack = list(reversed(u.named_children))
    while stack:
        n = stack.pop()
        if n.type in spec.block_types:
            first = n.named_children[0] if n.named_child_count else None
            if first is None:
                return None
            return max(u.start_point[0], first.start_point[0] - 1)
        stack.extend(reversed(n.named_children))
    return None


def _make(lang, u, start, end, name=None) -> Unit:
    name = name or _unit_name(u)
    prefix = _prefix(lang, u)
    return Unit(start, end, u.type, name, ".".join(prefix + [name]))


def _prefix(lang, u) -> list[str]:
    """Names of the enclosing classes and callback calls, outermost first."""
    spec = LANGUAGES[lang]
    parts = []
    a = u.parent
    while a is not None:
        if a.type in spec.container_types:
            n = container_name(lang, a)
            if n:
                parts.append(_single_line(n, NAME_LIMIT))
        elif a.type in CALL_TYPES:
            parts.append(_call_label(a))
        a = a.parent
    parts.reverse()
    return parts


def _unit_name(u) -> str:
    """A short label for u: the first name found breadth-first, at most 3 levels down."""
    level = [u]
    for _ in range(3):
        nxt = []
        for n in level:
            label = _node_label(n)
            if label:
                return label
            nxt.extend(n.named_children)
        level = nxt
    return f"<{u.type}>"


def _node_label(n) -> str | None:
    if n.type in CALL_TYPES:
        return _call_label(n)
    if n.type == "macro_invocation":
        m = _text(n.child_by_field_name("macro"))
        return _single_line(m, NAME_LIMIT) + "!" if m else None
    if n.type in ASSIGN_TYPES:
        field = "left"
    elif n.type == "init_declarator":  # C/C++: int x = 1;
        field = "declarator"
    else:
        field = "name"
    t = _text(n.child_by_field_name(field))
    return _single_line(t, NAME_LIMIT) if t else None


def _text(node) -> str | None:
    return node_text(node)


def _single_line(s: str, limit: int) -> str:
    return single_line(s, limit)
