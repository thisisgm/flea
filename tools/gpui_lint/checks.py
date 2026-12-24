"""Source rules, independent of the Cargo source provenance check."""
from functools import lru_cache
import re

from .lex import pairs, path_at
from .rust import calls, resolve, suffix_index
from .bindings import environments
from .fields import struct_fields

COLOR_HEX = re.compile(r"0x(?:[0-9a-fA-F]{6}|[0-9a-fA-F]{8})")
COLOR_TYPES = {"Hsla", "Hsla32", "Rgba", "Rgb", "Color", "Srgb", "Srgba"}
COLOR_CALLS = {"rgb", "rgba", "hsl", "hsla", "hex", "from_hex", "from_rgb", "from_rgba", "from_u32"}
COLOR_SETTERS = {"bg", "background", "border_color", "text_color", "color", "fill", "stroke"}
COLOR_NAMES = set("""aliceblue antiquewhite aqua aquamarine azure beige bisque black blanchedalmond blue blueviolet
brown burlywood cadetblue chartreuse chocolate coral cornflowerblue cornsilk crimson cyan darkblue darkcyan
darkgoldenrod darkgray darkgreen darkgrey darkkhaki darkmagenta darkolivegreen darkorange darkorchid darkred
darksalmon darkseagreen darkslateblue darkslategray darkslategrey darkturquoise darkviolet deeppink deepskyblue
dimgray dimgrey dodgerblue firebrick floralwhite forestgreen fuchsia gainsboro ghostwhite gold goldenrod gray
green greenyellow grey honeydew hotpink indianred indigo ivory khaki lavender lavenderblush lawngreen lemonchiffon
lightblue lightcoral lightcyan lightgoldenrodyellow lightgray lightgreen lightgrey lightpink lightsalmon
lightseagreen lightskyblue lightslategray lightslategrey lightsteelblue lightyellow lime limegreen linen magenta
maroon mediumaquamarine mediumblue mediumorchid mediumpurple mediumseagreen mediumslateblue mediumspringgreen
mediumturquoise mediumvioletred midnightblue mintcream mistyrose moccasin navajowhite navy oldlace olive olivedrab
orange orangered orchid palegoldenrod palegreen paleturquoise palevioletred papayawhip peachpuff peru pink plum
powderblue purple rebeccapurple red rosybrown royalblue saddlebrown salmon sandybrown seagreen seashell sienna
silver skyblue slateblue slategray slategrey snow springgreen steelblue tan teal thistle tomato transparent
turquoise violet wheat white whitesmoke yellow yellowgreen""".split())


# Sample input: crates/flea-gui/tests/g1_03/transport.rs belongs to the g1_03 test crate; every src/ file to the package's own.
# Returns the target and whether another package may call into it: src/main.rs and src/bin/ belong to binaries.
@lru_cache(maxsize=None)
def compilation_target(path):
    parts = path.split("/")
    base = parts.index("crates") + 2 if "crates" in parts else 0
    rest = parts[base:]
    if rest[:1] == ["src"]:
        return "/".join(parts[:base] + ["src"]), rest != ["src", "main.rs"] and rest[:2] != ["src", "bin"]
    elif rest[:1] in (["tests"], ["examples"], ["benches"]) and len(rest) > 1:
        key = rest[0] + "/" + rest[1].removesuffix(".rs")
    else:
        key = "/".join(rest[:1])
    return "/".join(parts[:base] + [key]), False


def image_decode(symbol):
    parts = symbol.split("::")
    if len(parts) > 1 and parts[0] == "image":
        return (parts[-1] in {"open", "load", "load_from_memory", "load_from_memory_with_format",
                              "from_decoder", "decode", "read_image", "into_frames", "collect_frames"}
                or (parts[-1] in {"new", "with_format"}
                    and (parts[-2] in {"ImageReader", "Reader"}
                         or ("codecs" in parts and "Decoder" in parts[-2]))))
    return parts[0] == "png" and parts[-2:] in (["Decoder", "new"], ["Decoder", "read_info"])


def blocking(symbol, args, method, helpers):
    parts = symbol.split("::")
    if symbol in helpers or parts[:2] == ["std", "fs"]:
        return True
    if parts[:2] == ["std", "io"] and any(p in parts for p in ("Read", "BufRead", "Write")):
        return parts[-1] in ("read", "read_exact", "read_to_end", "read_to_string", "read_line", "write", "write_all", "flush")
    if parts[:2] == ["reqwest", "blocking"] or parts[:1] in (["ureq"], ["attohttpc"]):
        return parts[-1] in ("get", "post", "put", "delete", "send", "call", "request")
    if parts[:2] in (["std", "net"], ["std", "process"]):
        return parts[-1] in ("connect", "bind", "accept", "send", "send_to", "recv", "recv_from",
                             "read", "write", "spawn", "output", "status", "wait", "wait_with_output")
    if symbol in ("std::thread::sleep", "std::thread::park", "std::thread::park_timeout"):
        return True
    if symbol in ("std::thread::JoinHandle::join", "std::sync::mpsc::Receiver::recv",
                  "std::sync::mpsc::Receiver::recv_timeout"):
        return True
    if parts[-1] in ("block_on", "spawn_blocking"):
        return True
    # gpui's Entity::read(cx) borrows entity state; an I/O read takes a buffer, never the app context.
    if method and parts[-1] == "read" and [t.value for t in args] in (["cx"], ["self", ".", "cx"]):
        return False
    if method and parts[-1] in ("wait", "wait_with_output", "output", "status", "exec", "read", "read_exact", "read_line",
                               "read_to_end", "read_to_string", "write_all", "accept", "connect",
                               "recv_timeout", "send_blocking", "recv_blocking"):
        return True
    return method and parts[-1] in ("join", "recv") and not args


def digits(literal):
    # Rust underscores are digit separators, so 0x1e_29_3b is the colour 0x1e293b.
    return literal.replace("_", "")


def immediate(ts, matched, start, stop):
    # Tokens of one argument list outside nested brackets: a nested call's numbers belong to that call.
    result, i = [], start
    while i < stop:
        if ts[i].value in ("(", "[", "{"):
            i = matched[i] + 1
            continue
        result.append(ts[i])
        i += 1
    return result


def allowed_hex_tokens(unit, entries, matched=None):
    """Only a named module-level constant can exempt its exact non-colour hex value."""
    if not entries:
        return set()
    ts = unit["tokens"]
    if matched is None:
        matched = unit.get("pairs")
        if matched is None:
            matched = pairs(ts)
    allowed, i = set(), 0
    while i < len(ts):
        if ts[i].value == "const" and i + 1 < len(ts):
            symbol = unit["module"] + "::" + ts[i + 1].value
            end = next((j for j in range(i + 2, len(ts)) if ts[j].value == ";"), len(ts))
            for entry in entries:
                if entry["symbol"] == symbol:
                    allowed.update(j for j in range(i + 2, end) if digits(ts[j].value) == entry["literal"])
        if ts[i].value in ("{", "(", "["):
            i = matched[i]
        i += 1
    return allowed


def resolve_call(symbol, function, candidates, known, suffixes=None):
    # Other targets can call into a library, but not into a package's tests, examples, or binaries.
    target = resolve(symbol, function, candidates, suffixes)
    if target in known:
        callee, library = compilation_target(known[target].path)
        if not library and callee != compilation_target(function.path)[0]:
            return symbol
    return target


def reachable(pending, edges):
    pending, seen = list(pending), set()
    while pending:
        name = pending.pop()
        if name not in seen:
            seen.add(name)
            pending.extend(edges[name])
    return seen


def background_only(known, foreground_roots, fields, function_targets, method_targets,
                    known_suffixes=None, function_suffixes=None, method_suffixes=None):
    edges, background_roots = {}, set()

    def targets(function, found):
        for symbol, _, _, method in found:
            target = resolve_call(symbol, function, method_targets if method else function_targets, known,
                                  method_suffixes if method else function_suffixes)
            if target in known:
                yield target

    for name, function in known.items():
        deferred = []
        direct = calls(function, known, fields, method_targets, background_calls=deferred,
                       known_suffixes=known_suffixes, method_suffixes=method_suffixes)
        edges[name] = set(targets(function, direct))
        background_roots.update(targets(function, deferred))
    deferred = reachable(background_roots, edges)
    # Unclassified callers can run synchronously, so their callees still need the drawing-unit check.
    foreground = reachable((known.keys() - deferred) | foreground_roots, edges)
    return deferred - foreground


# Color opacity blends ink and remains legal. Element opacity mutes every child.
ELEMENT_OPACITY_FILES = {
    # One thumbnail and no text or control under it; paint_image takes no opacity.
    "crates/flea-gui/src/list/element/cut_picture.rs",
    "crates/flea-gui/src/tabs/bar_element.rs",
}


def ancestor_opacity(ts, matched, index):
    if index < 2 or ts[index - 1].value != "." or ts[index + 1].value != "(":
        return False
    end = matched[index + 1]
    literal = "".join(token.value for token in ts[index + 2:end])
    if re.fullmatch(r"[0-9][0-9_]*(?:\.[0-9_]*)?(?:[eE][+-]?[0-9_]+)?(?:f32|f64)?", literal):
        if float(digits(literal.removesuffix("f32").removesuffix("f64"))) >= 1.0:
            return False
    after = [token.value for token in ts[end + 1:end + 3]]
    if after in ([".", "child"], [".", "children"], [".", "into_any_element"]):
        return True
    receiver = index - 2
    while receiver >= 0 and ts[receiver].value == ")":
        call = matched[receiver] - 1
        if call < 0:
            break
        if ts[call].value in {"div", "canvas", "img", "svg", "id", "size_full", "text_color",
                              "absolute", "relative", "items_center", "debug_selector", "child",
                              "children", "rounded", "flex", "flex_col", "size", "on_click"}:
            return True
        if call <= 1 or ts[call - 1].value != ".":
            break
        receiver = call - 2
    return receiver >= 0 and ts[receiver].value in {
        "d", "div", "element", "row", "line", "field", "button", "glyph",
        "control", "container", "root", "slot", "layer",
    }


# Loading and idle timers do not animate the UI.
SERVICE_DEADLINES = {
    ("crates/flea-gui/src/g2/drag_drop/spring.rs", "OPEN_MS"),
    ("crates/flea-gui/src/pane/swap.rs", "MIN_SHOW_MS"),
    ("src/ui_logic_doc_preview/markdown_figure_service.rs", "IDLE_EXIT_MS"),
    ("src/ui_logic_media_preview/player.rs", "STRIP_HIDE_MS"),
    ("src/ui_logic_preview_core/swap.rs", "MIN_SHOW_MS"),
}

# Only scroll physics, continuous orbit, and the decorative empty-folder mark use this curve.
CONTINUOUS_MOTION = {
    "crates/flea-gui/src/grid/glide.rs",
    "crates/flea-gui/src/input/mod.rs",
    "crates/flea-gui/src/input/scroll.rs",
    "src/ui_logic_model_preview/motion.rs",
    "src/ui_logic_status_feedback.rs",
}
TRANSITION_TIME = re.compile(r"(?:[A-Z]+_)*(?:OPEN|CLOSE|FADE(?:_IN|_OUT)?|TRANSITION|TWEEN|ENTER|EXIT|REVEAL|HIDE|SHOW|PRESS)_MS")


def motion_checks(path, ts):
    if path.endswith("_tests.rs"):
        return []
    errors = []
    decorative = set()
    if path == "src/ui_logic_status_feedback/empty.rs":
        for i, token in enumerate(ts[:-1]):
            if token.value == "fn" and ts[i + 1].value == "mark_progress":
                start = next(j for j in range(i + 2, len(ts)) if ts[j].value == "{")
                decorative.update(range(start, pairs(ts)[start]))
    for i, token in enumerate(ts):
        if token.value == "out_cubic" and path not in CONTINUOUS_MOTION and i not in decorative:
            errors.append(f"{path}:{token.line}: out_cubic is reserved for continuous motion")
        if (token.value == "const" and i + 1 < len(ts) and TRANSITION_TIME.fullmatch(ts[i + 1].value)
                and path not in CONTINUOUS_MOTION
                and (path, ts[i + 1].value) not in SERVICE_DEADLINES):
            errors.append(f"{path}:{token.line}: discrete transitions must settle on frame one")
    return errors


def source_checks(units, policy):
    errors, known = [], {}
    for unit in units:
        for function in unit["functions"]:
            # A test-only twin never shadows the product function of the same name.
            if not function.test:
                known[function.symbol] = function
    roots = set(policy["ui_callbacks"])
    for name in roots - known.keys():
        errors.append(f"callback registration names no function: {name}")
    roots.update(s for s in known if s.split("::")[-1] in ("paint", "prepaint"))
    registry = policy["hot_surfaces"]
    surfaces = {entry["path"] for entry in registry} | {entry["implementation"] for entry in registry if "implementation" in entry}
    helpers = set(policy["blocking_helpers"])
    methods = {name for name, function in known.items()
               if any(t.value == "self" and function.signature[j + 1].value != "::"
                      for j, t in enumerate(function.signature[:-1]))}
    exceptions = {(e["caller"], e["symbol"]): e["reason"] for e in policy["blocking_exceptions"]}
    fields = struct_fields(units)
    function_targets, method_targets = known.keys() | helpers, methods | helpers
    known_suffixes = suffix_index(known)
    function_suffixes = suffix_index(function_targets)
    method_suffixes = suffix_index(method_targets)
    pending, seen, drawing_decodes = list(roots), set(), []
    while pending:
        name = pending.pop()
        if name in seen or name not in known:
            continue
        seen.add(name)
        function = known[name]
        for symbol, line, args, method in calls(function, known, fields, method_targets,
                                                known_suffixes=known_suffixes, method_suffixes=method_suffixes):
            target = resolve_call(symbol, function, method_targets if method else function_targets, known,
                                  method_suffixes if method else function_suffixes)
            # A method's exception names it as written, before its receiver's type qualified it.
            written = symbol.rsplit("::", 1)[-1] if method else symbol
            if image_decode(target):
                errors.append(f"{function.path}:{line}: UI synchronous image decode {target} in {name}")
            if (blocking(target, args, method, helpers) and (name, target) not in exceptions
                    and (name, symbol) not in exceptions and (name, written) not in exceptions):
                errors.append(f"{function.path}:{line}: UI blocking call {target} in {name}")
            if target in known:
                pending.append(target)

    exempt = {entry["module"] for entry in policy["color_modules"]}

    cursor_files = set(policy["url_cursor_files"])
    row_edges = set(policy["row_edge_files"])
    for unit in units:
        path = unit["path"]
        ts = unit["tokens"]
        errors.extend(motion_checks(path, ts))
        for i, token in enumerate(ts):
            if token.value in {"cursor_pointer", "PointingHand"} and path not in cursor_files:
                errors.append(f"{path}:{token.line}: {token.value} is reserved for URL hyperlinks")
            qualified_edge = token.value == "edge" and [t.value for t in ts[max(0, i - 2):i]] == ["controls", "::"]
            if (qualified_edge or token.value in {"rounded_r", "rounded_l", "paint_edge"}) and path not in row_edges:
                errors.append(f"{path}:{token.line}: {token.value} is reserved for row painters")
        drawing = unit["elements"] or unit["path"] in surfaces
        if drawing:
            for function in unit["functions"]:
                if not function.test and function.symbol not in seen:
                    for symbol, line, _, _ in calls(function):
                        if image_decode(symbol):
                            drawing_decodes.append((function, line, symbol))
        if unit["module"] in exempt:
            if unit["elements"] or any(f.symbol in roots for f in unit["functions"]):
                errors.append(f"{unit['path']}: drawing/callback modules cannot be colour parsing exemptions")
            continue
        ts = unit["tokens"]
        matched = unit.get("pairs")
        if matched is None:
            matched = pairs(ts)
        if path.startswith("crates/flea-gui/src/") and path not in ELEMENT_OPACITY_FILES:
            for i, token in enumerate(ts[:-1]):
                if token.value == "opacity" and ancestor_opacity(ts, matched, i):
                    errors.append(f"{path}:{token.line}: element opacity obscures its children; use leaf ink")
        scopes = environments(ts, matched=matched)
        allowed = allowed_hex_tokens(unit, policy.get("non_color_hex_constants", []), matched=matched)
        signatures = {id(token) for function in unit["functions"] for token in function.signature}
        image_shadowed = any(t.value in ("mod", "struct", "enum", "type", "trait", "union")
                             and ts[j + 1].value == "image" for j, t in enumerate(ts[:-1]))
        for i, token in enumerate(ts):
            if unit["path"] in surfaces and token.kind == "number" and COLOR_HEX.fullmatch(digits(token.value)) and i not in allowed:
                errors.append(f"{unit['path']}:{token.line}: literal colour-sized hex {token.value}; use theme roles or a named non-colour constant exception")
            if token.kind != "ident" or id(token) in signatures or (i and ts[i - 1].value == "::"):
                continue
            environment = scopes[i]
            aliases = environment.aliases
            path, end = path_at(ts, i, aliases)
            name = path[-1]
            if end == len(ts):
                continue
            following = ts[end].value
            # A bare call under a gpui glob is gpui's unless the scope declares that name; a method or fn declaration is not a call.
            if environment.glob and following == "(" and len(path) == 1 and path[0] not in environment.items and path[0] not in environment.lets and not (i and ts[i - 1].value in (".", "fn")):
                path = ("gpui", path[0])
            image_pixel = path[:2] in (("image", "Rgb"), ("image", "Rgba")) and not image_shadowed
            constructor = not image_pixel and following in ("(", "{") and (name in COLOR_CALLS or any(p in COLOR_TYPES for p in path))
            gpui_symbol = path[0] == "gpui" or path[0].startswith("gpui_") or any(p in COLOR_TYPES for p in path)
            # A named colour is a call, a constant or a function value; a variant of a type that is not a colour type is not one.
            named = gpui_symbol and name.lower() in COLOR_NAMES and not any(p[0].isupper() and p not in COLOR_TYPES for p in path[:-1])
            literal = False
            if constructor:
                literal = any(t.kind in ("number", "string") for t in ts[end + 1:matched[end]])
            text_color = False
            if not (constructor and literal) and not named and following == "(" and name in COLOR_SETTERS - {"fill", "stroke"}:
                direct = immediate(ts, matched, end + 1, matched[end])
                text_color = (
                    any(t.kind == "number" for t in direct) or any(t.kind == "string" and (
                    t.value[1:-1].lower() in COLOR_NAMES or t.value[1:-1].startswith("#")) for t in direct)
                )
            if (constructor and literal) or named or text_color:
                errors.append(f"{unit['path']}:{token.line}: literal colour { '::'.join(path) }; use theme roles")

    if drawing_decodes:
        deferred = background_only(known, seen, fields, function_targets, method_targets,
                                   known_suffixes, function_suffixes, method_suffixes)
        for function, line, symbol in drawing_decodes:
            if function.symbol not in deferred:
                errors.append(f"{function.path}:{line}: UI synchronous image decode {symbol} in {function.symbol}")

    by_path = {unit["path"]: unit for unit in units}
    if sorted(r["name"] for r in registry) != ["columns", "grid", "list", "long_menus"]:
        errors.append("hot surfaces must register list, columns, grid and long_menus exactly once")
    for entry in registry:
        path = entry["path"]
        unit = by_path.get(path)
        if not unit:
            errors.append(f"{path}: registered hot surface source is missing")
            continue
        painter = entry.get("canvas_painter")
        if painter:
            pending_hot = [f.symbol for f in unit["functions"] if not f.test]
            if f"{unit['module']}::{painter}" not in pending_hot:
                errors.append(f"{path}: registered canvas painter {painter} is missing")
        else:
            implementation = entry.get("implementation", path)
            impl = by_path.get(implementation)
            element = entry["element"]
            if not impl or element not in impl["elements"]:
                errors.append(f"{implementation}: registered hot surface has no custom Element {element}")
                continue
            methods = {f.symbol.rsplit("::", 1)[-1] for f in impl["functions"]
                       if not f.test and f.symbol.rsplit("::", 2)[-2] == element}
            if not {"request_layout", "prepaint", "paint"} <= methods:
                errors.append(f"{implementation}: custom Element must implement layout, prepaint and paint")
            pending_hot = [f.symbol for u in (unit, impl) for f in u["functions"] if not f.test]
        if "row_height" in entry:
            # List and columns have a shared baseline; grid and menu derive heights from their live metrics.
            height = entry["row_height"]
            height_path = entry.get("row_height_path", path)
            height_unit = by_path.get(height_path)
            values = [t.value for t in height_unit["tokens"] if t.kind in ("ident", "punct")] if height_unit else []
            if not any(values[i:i + 2] == ["const", height] for i in range(len(values) - 1)):
                errors.append(f"{height_path}: missing fixed row height {height}")
            elif height_unit is not unit and not any(t.kind == "ident" and t.value == height for t in unit["tokens"]):
                errors.append(f"{path}: Element file does not use its fixed row height {height}")
        seen_hot = set()
        while pending_hot:
            name = pending_hot.pop()
            if name in seen_hot or name not in known:
                continue
            seen_hot.add(name)
            function = known[name]
            for symbol, line, _, method in calls(function, known, known_suffixes=known_suffixes):
                if symbol.split("::")[-1] in ("div", "child", "children", "uniform_list"):
                    errors.append(f"{function.path}:{line}: hot surface builds child tree with {symbol}")
                target = resolve(symbol, function, known, known_suffixes)
                if target in known:
                    pending_hot.append(target)
    if not units or not registry:
        errors.append("empty native source or hot-surface scan")
    return sorted(set(errors))
