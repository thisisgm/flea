"""Rust item scopes and calls used by the native architecture checks."""
from dataclasses import dataclass
from pathlib import Path
from .lex import pairs, path_at, scope_aliases
from .bindings import environments
from .fields import receiver_type


@dataclass
class Function:
    symbol: str
    module: str
    path: str
    line: int
    body: list
    aliases: dict
    signature: list
    test: bool = False


def functions(ts, module, path, owns_directory=False, matched=None):
    if matched is None:
        matched = pairs(ts)
    found, elements, file_mods = [], set(), []
    source = Path(path)
    directory = source.parent if owns_directory or source.name == "mod.rs" else source.with_suffix("")

    # Sample: `#![allow(dead_code)] #![cfg(test)]` applies to the entire enclosing scope.
    def inner_test(start, end):
        at = start
        while at + 2 < end and [t.value for t in ts[at:at + 3]] == ["#", "!", "["]:
            close = matched[at + 2]
            if [t.value for t in ts[at + 3:close]] == ["cfg", "(", "test", ")"]:
                return True
            at = close + 1
        return False

    # Sample: `cfg_attr(unix, path="shared.rs")`; unknown conditions retain both possible product paths.
    def conditional_paths(attribute):
        if attribute[:2] != ["cfg_attr", "("] or attribute[-1:] != [")"]:
            return [], False
        parts, start, depth = [], 2, 0
        for at in range(2, len(attribute) - 1):
            if attribute[at] in ("(", "["):
                depth += 1
            elif attribute[at] in (")", "]"):
                depth -= 1
            elif attribute[at] == "," and depth == 0:
                parts.append(attribute[start:at])
                start = at + 1
        parts.append(attribute[start:-1])
        paths, default_test = [], False
        for meta in parts[1:]:
            if meta[:2] == ["path", "="] and len(meta) == 3:
                paths.append((meta[2][1:-1], parts[0] == ["test"]))
                default_test = default_test or parts[0] == ["not", "(", "test", ")"]
            else:
                nested, _ = conditional_paths(meta)
                paths.extend((path, test or parts[0] == ["test"]) for path, test in nested)
        return paths, default_test

    def walk(start, end, scope, inherited=None, child_module=False, test=False, folder=directory, inline=False):
        test = test or inner_test(start, end)
        aliases = scope_aliases(ts, inherited or {}, child_module, start, end, matched)
        i = start
        # Sample: `#[cfg(test)]` and `#[path = "other/bridge.rs"]` lexed as `#`, `[`, ..., `]` before an item.
        # A #[cfg(test)] item never compiles into the product, so it is no UI path; #[path] names its file.
        test_only, target, conditional, default_test = False, None, [], False
        while i < end:
            value = ts[i].value
            if value == "#" and i + 1 < end and ts[i + 1].value == "[":
                attribute = [t.value for t in ts[i + 2:matched[i + 1]]]
                test_only = test_only or attribute in (["cfg", "(", "test", ")"], ["test"])
                if attribute[:2] == ["path", "="] and len(attribute) == 3:
                    target = attribute[2][1:-1]
                alternatives, fallback_test = conditional_paths(attribute)
                conditional.extend(alternatives)
                default_test = default_test or fallback_test
                i = matched[i + 1] + 1
            elif value == ";":
                test_only, target, conditional, default_test = False, None, [], False
                i += 1
            elif ts[i].kind == "ident" and value in ("impl", "mod", "fn"):
                opening = i + 1
                while opening < end and ts[opening].value not in ("{", ";"):
                    if ts[opening].value in ("(", "["):
                        opening = matched[opening]
                    opening += 1
                if opening == end or ts[opening].value != "{":
                    if value == "mod":
                        for chosen, branch_test in [(target, default_test), *conditional]:
                            if chosen is not None:
                                choices = [(folder if inline else source.parent) / chosen]
                            else:
                                child = folder / ts[i + 1].value
                                choices = [child.with_suffix(".rs"), child / "mod.rs"]
                            file_mods.append(([str(p) for p in choices], test or test_only or branch_test, chosen is not None))
                    test_only, target, conditional, default_test = False, None, [], False
                    i = opening + 1
                    continue
                closing = matched[opening]
                header = [t.value for t in ts[i + 1:opening]]
                if value == "fn":
                    found.append(Function("::".join((*scope, header[0])), module, path,
                                          ts[i].line, ts[opening + 1:closing], aliases,
                                          ts[i + 1:opening], test or test_only or inner_test(opening + 1, closing)))
                elif value == "mod":
                    for chosen, branch_test in [(target, default_test), *conditional]:
                        child = ((folder if inline else source.parent) / chosen
                                 if chosen is not None else folder / header[0])
                        walk(opening + 1, closing, (*scope, header[0]), aliases, True,
                             test or test_only or branch_test, child, True)
                else:
                    if "for" in header:
                        name = header[header.index("for") + 1]
                        if "Element" in header[:header.index("for")] and not (test or test_only or inner_test(opening + 1, closing)):
                            elements.add(name)
                    else:
                        # Skip impl generics before its target type.
                        depth, name = 0, None
                        for token in header:
                            if token == "<":
                                depth += 1
                            elif token == ">":
                                depth -= 1
                            elif depth == 0:
                                name = token
                                break
                    if name:
                        walk(opening + 1, closing, (*scope, name), aliases,
                             test=test or test_only, folder=folder, inline=inline)
                test_only, target, conditional, default_test = False, None, [], False
                i = closing + 1
            elif value == "{":
                test_only, target, conditional, default_test = False, None, [], False
                i = matched[i] + 1
            elif value in ("(", "["):
                i = matched[i] + 1
            else:
                i += 1

    walk(0, len(ts), tuple(module.split("::")))
    merged = {}
    for function in found:
        key = function.symbol, function.path, function.line
        if key in merged:
            merged[key].test = merged[key].test and function.test
        else:
            merged[key] = function
    return list(merged.values()), elements, file_mods


def generic_end(ts, index):
    if index + 1 >= len(ts) or ts[index].value != "::" or ts[index + 1].value != "<":
        return index
    depth = 0
    for j in range(index + 1, len(ts)):
        if ts[j].value == "<":
            depth += 1
        elif ts[j].value == ">":
            depth -= 1
            if depth == 0:
                return j + 1
    return index


def receiver_path(ts, last, matched, aliases):
    if last < 0 or ts[last].value != ")":
        return ()
    opening = matched[last]
    begin = opening - 1
    while begin > 1 and ts[begin - 1].value == "::":
        begin -= 2
    path, end = path_at(ts, begin, aliases)
    if end != opening:
        return ()
    if begin > 1 and ts[begin - 1].value == ".":
        parent = receiver_path(ts, begin - 2, matched, aliases)
        if parent == ("std", "thread", "Builder", "new") and path in (("name",), ("stack_size",)):
            return parent
        if parent == ("background_executor",) and path == ("clone",):
            return parent
    return path


def image_reader_type(path):
    return path[:1] == ("image",) and (path[-1] in ("ImageReader", "Reader", "ImageDecoder") or "codecs" in path)


# Sample input: tokens of "image::ImageReader::open(\"x\")?" or "reader.with_guessed_format()?".
def bound_image_reader(expression, path, end, local_types):
    if len(expression) == 1 and expression[0].kind == "ident":
        return local_types.get(expression[0].value)
    if (len(expression) >= 4 and expression[0].kind == "ident"
            and expression[0].value in local_types
            and expression[1].value == "." and expression[2].value == "with_guessed_format"):
        kind = local_types[expression[0].value]
        opening = generic_end(expression, 3)
    else:
        kind = path[:-1]
        if not image_reader_type(kind) or path[-1] not in ("open", "new", "with_format"):
            return None
        opening = generic_end(expression, end)
    if opening == len(expression) or expression[opening].value != "(":
        return None
    matched = pairs(expression)
    after = matched[opening] + 1
    tail = [t.value for t in expression[after:]]
    if tail in ([], ["?"]):
        return kind
    if tail[:3] in ([".", "unwrap", "("], [".", "expect", "("]) and matched[after + 2] == len(expression) - 1:
        return kind
    return None


def calls(function, known=None, fields=None, methods=(), *, background_calls=None,
          known_suffixes=None, method_suffixes=None):
    """Return foreground calls and optionally collect calls behind proven thread boundaries."""
    ts = function.body
    matched = pairs(ts)
    result = []
    skipped = set()
    statement = 0
    has_let = False
    aliases = dict(function.aliases)
    process_variables, image_readers = set(), {}

    def returns_command(path):
        if path == ("std", "process", "Command", "new"):
            return True
        if not known:
            return False
        target = known.get(resolve("::".join(path), function, known, known_suffixes))
        if target is None:
            return False
        signature = target.signature
        arrow = next((j for j, t in enumerate(signature) if t.value == "->"), len(signature))
        return any(path_at(signature, j, target.aliases)[0] == ("std", "process", "Command")
                   for j in range(arrow + 1, len(signature)) if signature[j].kind == "ident")
    signature = function.signature
    for j, token in enumerate(signature):
        if token.value == ":" and j and j + 1 < len(signature):
            k = j + 1
            while k < len(signature) and signature[k].value in ("&", "mut"):
                k += 1
            if k >= len(signature):
                continue
            kind, _ = path_at(signature, k, aliases)
            if kind == ("std", "process", "Command"):
                process_variables.add(signature[j - 1].value)
            elif image_reader_type(kind):
                image_readers[signature[j - 1].value] = kind
    scopes = environments(ts, aliases, local_types=image_readers, infer_type=bound_image_reader, matched=matched)
    for i, token in enumerate(ts):
        if i in skipped and background_calls is None:
            continue
        if token.kind == "punct" and token.value == ";":
            statement = i + 1
            has_let = False
        elif token.kind == "ident" and token.value == "let":
            has_let = True
        if token.value != "<" and (token.kind != "ident" or (i and ts[i - 1].value == "::")):
            continue
        aliases = scopes[i].aliases
        path, end = path_at(ts, i, aliases)
        if not path:
            continue
        # A local function alias remains the same call, even without use syntax.
        variable = None
        if has_let:
            before_values = [t.value for t in ts[statement:i]]
            if "let" in before_values:
                offset = len(before_values) - before_values[::-1].index("let")
                binding = before_values[offset:]
                if binding[:1] == ["mut"]:
                    binding = binding[1:]
                if len(binding) >= 2 and binding[1] in ("=", ":") and binding[-1] == "=":
                    variable = binding[0]
        end = generic_end(ts, end)
        if end >= len(ts) or ts[end].value != "(":
            continue
        close = matched[end]
        method = i > 0 and ts[i - 1].value == "."
        if variable and returns_command(path):
            process_variables.add(variable)
        if method and path[-1] == "spawn":
            process_builder = any(returns_command(path_at(ts, k, aliases)[0])
                                  for k in range(statement, i) if ts[k].kind == "ident")
            if (i > 1 and ts[i - 2].value in process_variables) or process_builder:
                path = ("std", "process", "Command", "spawn")
        if method and i > 1 and (i == 2 or ts[i - 3].value not in (".", "::")):
            reader = scopes[i].local_types.get(ts[i - 2].value)
            if reader:
                path = (*reader, path[-1])
        receiver = receiver_path(ts, i - 2, matched, aliases) if method else ()
        builder = receiver == ("std", "thread", "Builder", "new")
        background = path == ("std", "thread", "spawn") or (
            method and path[-1] == "spawn" and (receiver == ("background_executor",) or builder))
        if background:
            # A directly supplied closure body, including an expression, runs after the thread boundary.
            opening = end + 1
            while opening < close and ts[opening].value in ("async", "move"):
                opening += 1
            direct = False
            if opening < close and ts[opening].value == "|":
                other = next((j for j in range(opening + 1, close) if ts[j].value == "|"), close)
                opening = other + 1
                direct = other < close
            elif opening < close and ts[opening].value == "{":
                direct = ts[end + 1].value == "async"
            if direct:
                skipped.update(range(opening, close))
        awaited = close + 2 < len(ts) and ts[close + 1].value == "." and ts[close + 2].value == "await"
        # A method on a field chain names its declared type when that type declares it; an alias, a wrapper or an `impl super::T` keeps the name as written.
        kind = receiver_type(ts, i, function, fields) if method and fields else None
        if kind and resolve(f"{kind}::{path[-1]}", function, methods, method_suffixes) in methods:
            path = (kind, path[-1])
        # Async channel receives are not blocking mpsc receives; std::fs calls remain forbidden.
        destination = background_calls if i in skipped else result
        destination.append(("::".join(path), token.line, ts[end + 1:close], method and not (path[-1] == "recv" and awaited)))
    return result


def suffix_index(known):
    """Map every `::`-delimited suffix in known to its unique symbol, or None when ambiguous."""
    index = {}
    for symbol in known:
        pos = symbol.find("::")
        while pos >= 0:
            suffix = symbol[pos + 2:]
            index[suffix] = None if suffix in index else symbol
            pos = symbol.find("::", pos + 2)
    return index


def resolve(symbol, function, known, suffixes=None):
    parts = symbol.split("::")
    if parts[0] == "crate":
        parts[0] = function.module.split("::")[0]
    elif parts[0] == "Self":
        return "::".join(function.symbol.split("::")[:-1] + parts[1:])
    elif parts[0] == "self":
        parts = function.module.split("::") + parts[1:]
    elif parts[0] == "super":
        parts = function.module.split("::")[:-1] + parts[1:]
    name = "::".join(parts)
    if name in known:
        return name
    for prefix in (function.symbol.rsplit("::", 1)[0], function.module):
        if prefix + "::" + name in known:
            return prefix + "::" + name
    if suffixes is not None:
        hit = suffixes.get(name)
        return hit if hit is not None else name
    matches = [s for s in known if s.endswith("::" + name)]
    return matches[0] if len(matches) == 1 else name
