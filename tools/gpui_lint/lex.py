"""Rust tokens with source positions; comments and literals are opaque."""
import re
from typing import NamedTuple


class Token(NamedTuple):
    value: str
    kind: str
    line: int


# One scan names every token: matching source[i:] per pattern would copy the rest of the file each time.
TOKEN = re.compile(r"""
    (?P<space>(?:\s+|//[^\n]*)+)
  | (?P<comment>/\*)
  | (?P<raw>(?:br|cr|r)(?P<hashes>\#*)"(?:(?P<text>.*?)"(?P=hashes))?)
  | [bc]?(?P<string>"(?:[^"\\]|\\.)*(?P<closed>"?))
    # A lifetime has no closing quote; escaped and Unicode chars are single opaque tokens.
  | (?P<char>b?'(?:\\(?:u\{[0-9a-fA-F_]+\}|x[0-9a-fA-F]{2}|[^\n])|[^'\\\n])')
  | (?P<ident>(?:r\#)?[^\W\d]\w*|_\w*)
  | (?P<number>0[xob][0-9a-fA-F_]+|\d\w*(?:\.\d\w*)?(?:[eE][+-]?\d+)?)
  | (?P<punct>::|->|=>|\.\.=|\.\.|.)
""", re.S | re.X)
COMMENT_EDGE = re.compile(r"/\*|\*/")


# Sample input: "/* a /* b */ c */ d" from 0, whose nested comment ends before " d"; an unclosed one gives None.
def comment_end(source, start):
    depth = 0
    for edge in COMMENT_EDGE.finditer(source, start):
        depth += 1 if edge[0] == "/*" else -1
        if not depth:
            return edge.end()
    return None


# Sample input: Rust source "let c = 0x1e_29_3b; // note", lexed into tokens with line numbers.
def tokens(source):
    result = []
    # Token._make without its Python-level call, which would run once per token.
    add, new = result.append, tuple.__new__
    i, line = 0, 1
    while i < len(source):
        for match in TOKEN.finditer(source, i):
            kind = match.lastgroup
            if kind == "space":
                line += match[0].count("\n")
            elif kind == "ident":
                add(new(Token, (match[0].removeprefix("r#"), kind, line)))
            elif kind == "comment":
                break
            elif kind == "string":
                if not match["closed"]:
                    raise ValueError(f"line {line}: unterminated string")
                add(new(Token, (match[kind], kind, line)))
                line += match[0].count("\n")
            elif kind == "raw":
                if match["text"] is None:
                    raise ValueError(f"line {line}: unterminated raw string")
                add(new(Token, ('"' + match["text"] + '"', "string", line)))
                line += match[0].count("\n")
            else:
                add(new(Token, (match[0], kind, line)))
        else:
            break
        # Nested block comments are no regular language, so the scan resumes after one.
        start, i = match.start(), comment_end(source, match.start())
        if i is None:
            raise ValueError(f"line {line}: unterminated block comment")
        line += source.count("\n", start, i)
    return result


OPENING = {"(": None, "[": None, "{": None, ")": "(", "]": "[", "}": "{"}


def pairs(ts):
    stack, matched = [], {}
    # Literals keep their quotes, so only punctuation can equal a bracket.
    for i, token in enumerate(ts):
        if token[0] not in OPENING:
            continue
        opening = OPENING[token[0]]
        if opening is None:
            stack.append(i)
        else:
            if not stack or ts[stack[-1]].value != opening:
                raise ValueError(f"line {token.line}: unmatched {token.value}")
            start = stack.pop()
            matched[start] = i
            matched[i] = start
    if stack:
        raise ValueError(f"line {ts[stack[-1]].line}: unclosed delimiter")
    return matched


# Sample input: tokens of "use std::{fs::{self, File as F}, io::*};", which aliases F to std::fs::File.
def use_aliases(ts, parent=None, start=0, end=None, matched=None):
    """Expand Rust use trees, including renames, nested groups and self imports."""
    stop = len(ts) if end is None else end
    aliases = {}

    def tree(part, prefix=()):
        values = [t.value for t in part]
        if "{" in values:
            opening = values.index("{")
            base = prefix + tuple(v for v in values[:opening] if v != "::")
            depth, begin = 0, opening + 1
            for j in range(begin, len(values)):
                if values[j] == "{":
                    depth += 1
                elif values[j] == "}":
                    if depth == 0:
                        tree(part[begin:j], base)
                        break
                    depth -= 1
                elif values[j] == "," and depth == 0:
                    tree(part[begin:j], base)
                    begin = j + 1
            return
        if not values:
            return
        rename = values.index("as") if "as" in values else len(values)
        path = prefix + tuple(v for v in values[:rename] if v != "::")
        if path and path[-1] == "self":
            path = path[:-1]
        if not path:
            return
        name = values[rename + 1] if rename < len(values) else path[-1]
        if name == "*":
            if path[:-1] == ("super",):
                for item, target in (parent or {}).items():
                    aliases.setdefault(item, target)
                return
            exports = {
                ("std", "fs"): "File OpenOptions read read_to_string read_dir metadata symlink_metadata canonicalize write copy rename remove_file remove_dir remove_dir_all create_dir create_dir_all set_permissions hard_link read_link",
                ("std", "thread"): "Builder JoinHandle sleep spawn park park_timeout",
                ("std", "process"): "Command Child exit id",
                ("std", "net"): "TcpStream TcpListener UdpSocket",
            }
            for item in exports.get(path[:-1], "").split():
                aliases[item] = path[:-1] + (item,)
            return
        aliases[name] = path

    matched = matched or pairs(ts)
    i = start
    while i < stop:
        token = ts[i]
        if token.kind == "ident" and token.value == "use":
            end = next((j for j in range(i + 1, stop) if ts[j].value == ";"), stop)
            tree(ts[i + 1:end])
            i = end
        if token.value == "extern" and i + 5 < stop and ts[i + 1].value == "crate" and ts[i + 3].value == "as":
            aliases[ts[i + 4].value] = (ts[i + 2].value,)
        if i < stop and ts[i].value in ("{", "(", "["):
            i = matched[i]
        i += 1
    return aliases


# Sample input: tokens of "Vec::<u8>::new()" from index i, with the head resolved through aliases.
def path_at(ts, i, aliases):
    if ts[i].value == "<":
        receiver, end = path_at(ts, i + 1, aliases)
        if end < len(ts) and ts[end].value == "<":
            depth = 1
            end += 1
            while end < len(ts) and depth:
                depth += (ts[end].value == "<") - (ts[end].value == ">")
                end += 1
        if receiver and end + 2 < len(ts) and ts[end].value == ">" and ts[end + 1].value == "::":
            tail, last = path_at(ts, end + 2, {})
            return receiver + tail, last
        return (), i
    if ts[i].kind != "ident":
        return (), i
    values = [ts[i].value]
    end = i + 1
    while end + 1 < len(ts) and ts[end].value == "::":
        if ts[end + 1].kind == "ident":
            values.append(ts[end + 1].value)
            end += 2
        elif ts[end + 1].value == "<":
            depth, cursor = 1, end + 2
            while cursor < len(ts) and depth:
                depth += (ts[cursor].value == "<") - (ts[cursor].value == ">")
                cursor += 1
            if depth:
                break
            end = cursor
        else:
            break
    head = aliases.get(values[0], (values[0],))
    return tuple(head) + tuple(values[1:]), end


# Sample input: the tokens from start to end of one block, whose brackets the caller has already matched.
def scope_aliases(ts, start, end, matched, parent, module=False):
    aliases = {} if module else dict(parent)
    for name, path in use_aliases(ts, parent, start, end, matched).items():
        if path[:1] == ("super",) and len(path) > 1:
            aliases[name] = parent.get(path[1], path[:2]) + path[2:]
        else:
            aliases[name] = aliases.get(path[0], (path[0],)) + path[1:]
    return aliases
