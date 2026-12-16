#!/usr/bin/env bash
# Exercise figure rendering, hostile inputs, limits, EOF, and helper refusals.
set -u
. "$(dirname "$0")/../tools/flea-sandbox-guard"
cd "$(dirname "$0")/.." || exit 1
export FLEA_UI="${FLEA_UI:-$PWD/ui}"
# Run from source by default; the bytecode checks turn the cache back on.
export FLEA_FIGURE_CACHE=off

fleabin="$PWD/target/debug/flea"
[ -x "$fleabin" ] || {
    echo "markdown-figures.sh: no debug binary at $fleabin, run cargo build first"
    exit 1
}
python3 tests/figure-helper-start.py "$fleabin" || exit 1
python3 tests/figure-harness.py || exit 1
env -u FLEA_FIGURE_CACHE python3 tests/figure-bytecode.py "$fleabin" || exit 1
# FLEA_QJS names the engine: an absolute executable path wins, then the Arch system binary, then the dev tree copy.
resolve_qjs() {
    if [ -n "${FLEA_QJS:-}" ] && [ "${FLEA_QJS#/}" != "${FLEA_QJS}" ] && [ -x "${FLEA_QJS}" ]; then
        printf '%s\n' "${FLEA_QJS}"
    elif [ -x /usr/bin/qjs ]; then
        printf '%s\n' /usr/bin/qjs
    elif [ -x "$PWD/.superpowers/tools/qjs" ]; then
        printf '%s\n' "$PWD/.superpowers/tools/qjs"
    else
        return 1
    fi
}
qjs=$(resolve_qjs) || {
    echo "markdown-figures.sh: no qjs (FLEA_QJS=${FLEA_QJS:-unset}, /usr/bin/qjs, $PWD/.superpowers/tools/qjs)"
    exit 1
}

test_root="$FIXTURE_ROOT/flea-markdown-figures-$$"
sandbox_make "$test_root"
cleanup() {
    sandbox_remove "$test_root"
}
trap cleanup EXIT

# Only a detected denial of user namespaces permits the direct-engine test fallback.

# Bound the jailed startup probe so a broken helper cannot hold the suite open.
PROBE_BOUND_SECONDS=10
# The probe and the first drive run with no home, so the launcher builds no cache and the whole corpus runs from source.
nocache=(env -u HOME -u XDG_CACHE_HOME)
probe_out=$(printf '%s\n' '{"id":1,"kind":"math","source":"x^2","display":false,"theme":{"bg":"#101315","fg":"#c0caf5"}}' | FLEA_QJS="$qjs" timeout "$PROBE_BOUND_SECONDS" "${nocache[@]}" "$fleabin" --figure-helper 2> "$test_root/probe.stderr")
probe_rc=$?
# Sample input: {"id":1,"svg":"<svg/>"}, exactly one successful answer to the probe.
if [ "$probe_rc" -eq 0 ] && [ ! -s "$test_root/probe.stderr" ] && printf '%s' "$probe_out" | python3 -c '
import json
import sys
try:
    reply = json.load(sys.stdin)
    valid = reply.get("id") == 1 and reply.get("svg", "").startswith("<svg") and "error" not in reply
except (ValueError, AttributeError):
    valid = False
sys.exit(not valid)
'; then
    engine=("${nocache[@]}" "$fleabin" --figure-helper)
    jailed=1
    echo "markdown-figures.sh: driving the jailed helper"
elif [ "$probe_rc" -ne 0 ] && grep -q '^bwrap: No permissions to create new namespace' "$test_root/probe.stderr"; then
    engine=("$qjs" "$PWD/ui/vendor/figure-helper.mjs")
    jailed=0
    echo "markdown-figures.sh: SKIP no user namespaces in this container, driving qjs direct"
    cat "$test_root/probe.stderr"
else
    echo "markdown-figures.sh: FAIL jailed probe exited $probe_rc without a valid answer"
    cat "$test_root/probe.stderr"
    exit 1
fi

# One python driver builds every request, so the shell never quotes a formula.
cat > "$test_root/drive.py" <<'EOF'
import json, os, subprocess, sys
import re
from collections import Counter
*command, outdir = sys.argv[1:]
# xmlns is a namespace, never a fetch, so it is stripped before the check.
def clean(svg):
    return re.sub(r'xmlns(?::\w+)?="[^"]*"', "", svg)
theme = {"bg": "#101315", "fg": "#c0caf5", "accent": "#7aa2f7", "font": "monospace", "bodyPx": 14}
maths = ["\\frac{a}{b}", "\\int_0^1 x^2\\,dx", "\\sum_{n=1}^{\\infty}\\frac{1}{n^2}",
    "\\begin{matrix}a&b\\\\c&d\\end{matrix}", "\\begin{aligned}x&=1\\\\y&=2\\end{aligned}",
    "x^2", "\\sqrt{2}", "\\alpha+\\beta=\\gamma",
    "\\lim_{x\\to0}\\frac{\\sin x}{x}", "\\binom{n}{k}=\\frac{n!}{k!(n-k)!}"]
diags = ["flowchart TD\n    A --> B", "sequenceDiagram\n    A->>B: hi",
    "stateDiagram-v2\n    A --> B", "classDiagram\n    A <|-- B",
    "erDiagram\n    A ||--|| B : has", "xychart-beta\n    x-axis [a, b]\n    bar [1, 2]"]
# Sample input: {"id":1,"kind":"math","source":"\\frac{a}{b}","display":true,"theme":{...}}.
reqs = []
for i, m in enumerate(maths):
    reqs.append({"id": 10 + i, "kind": "math", "source": m, "display": True, "theme": theme})
for i, d in enumerate(diags):
    reqs.append({"id": 20 + i, "kind": "mermaid", "source": d, "display": True, "theme": theme})
# The malformed pair, then a good request proving the loop survived both.
reqs.append({"id": 30, "kind": "math", "source": "\\frac{unclosed", "display": True, "theme": theme})
reqs.append({"id": 31, "kind": "mermaid", "source": "not a diagram {{{", "display": True, "theme": theme})
reqs.append({"id": 32, "kind": "math", "source": "x^2", "display": False, "theme": theme})
# The hostile trio: two formulas that must fail, one diagram unwrapped to no link.
reqs.append({"id": 40, "kind": "math", "source": "\\href{http://127.0.0.1:18037/x}{click}", "display": True, "theme": theme})
reqs.append({"id": 41, "kind": "math", "source": "\\url{http://127.0.0.1:18037/y}", "display": True, "theme": theme})
reqs.append({"id": 42, "kind": "mermaid", "source": "flowchart TD\n    A --> B\n    click A href \"http://127.0.0.1:18037/evil\"", "display": True, "theme": theme})
big = "flowchart TD\n" + "A-->B\n" * 8000
reqs.append({"id": 43, "kind": "mermaid", "source": big, "display": True, "theme": theme})
body = "".join(json.dumps(r) + "\n" for r in reqs[:3])
# A line that is not JSON at all: it answers id 0 and the loop survives it.
body += "this is not json\n"
body += "".join(json.dumps(r) + "\n" for r in reqs[3:])
p = subprocess.run(command, input=body, capture_output=True, text=True, timeout=300)
# Sample input: {"id":0,"bundle":"math","from":"bytecode"}, the load report a helper prints under FLEA_FIGURE_REPORT=1; it is not an answer.
raw = p.stdout.splitlines()
parsed = [json.loads(l) for l in raw]
reports = [(a["bundle"], a["from"]) for a in parsed if "bundle" in a]
lines = [a for a in parsed if "bundle" not in a]
# The tag names this run's answers, so a later run over the bytecode can be compared byte for byte.
open(outdir + "/answers-" + os.environ.get("FIG_TAG", "source") + ".txt", "w").write("".join(l + "\n" for l, a in zip(raw, parsed) if "bundle" not in a))
reply_counts = Counter(a["id"] for a in lines)
by_id = {a["id"]: a for a in lines}
fails = []
def check(cond, why):
    print(("PASS " if cond else "FAIL ") + why)
    if not cond:
        fails.append(why)
# The malformed input is one request too, answered once under id 0.
request_counts = Counter(r["id"] for r in reqs)
request_counts[0] += 1
check(reply_counts == request_counts, "every request answered once under its own id")
check(len(lines) == len(reqs) + 1, "reply count equals request count including the malformed line")
expect = os.environ.get("FIG_EXPECT_FROM")
if expect:
    check(reports == [("math", expect), ("mermaid", expect)], "the helper loaded math and mermaid from %s, reported %s" % (expect, reports))
check(p.returncode == 0, "EOF ends the helper with exit 0")
check(p.stderr == "", "a clean run writes nothing on stderr")
forbidden = ["http:", "https:", "@import", "<script", "<image", "foreignObject", "127.0.0.1"]
for i in range(10):
    a = by_id.get(10 + i, {})
    svg = a.get("svg", "")
    check(svg.startswith("<svg"), "formula %d renders an svg" % i)
    check(all(w not in clean(svg) for w in forbidden), "formula %d passes checkSafe" % i)
for i in range(6):
    a = by_id.get(20 + i, {})
    svg = a.get("svg", "")
    check(svg.startswith("<svg"), "diagram %d renders an svg" % i)
    check(all(w not in clean(svg) for w in forbidden), "diagram %d passes checkSafe" % i)
check("error" in by_id.get(30, {}), "the malformed formula answers error")
check("error" in by_id.get(31, {}), "the malformed diagram answers error")
check("error" in by_id.get(0, {}), "a line that is not JSON answers error under id 0")
check(by_id.get(32, {}).get("svg", "").startswith("<svg"), "the loop survives the malformed pair")
check("error" in by_id.get(40, {}), "the hostile href never reaches an svg")
check("error" in by_id.get(41, {}), "the hostile url never reaches an svg")
click = by_id.get(42, {}).get("svg", "")
check(click.startswith("<svg") and "127.0.0.1" not in click, "the hostile click unwraps to no link")
check(by_id.get(43, {}).get("error", "") == "diagram over 32 KiB", "the oversize source is refused")
if not fails:
    open(outdir + "/node-theme.json", "w").write(json.dumps(theme))
    open(outdir + "/node-expected.json", "w").write(json.dumps({"frac": by_id[10]["svg"], "flow": by_id[20]["svg"]}))
print("DONE failures=%d" % len(fails))
sys.exit(1 if fails else 0)
EOF

# The figure tests run under quickjs-ng, the product's engine and the only one the CI image has; node runs them again where it exists.
js_runners=("$qjs")
command -v node >/dev/null && js_runners+=(node)
for runner in "${js_runners[@]}"; do
    for figure_test in figure-cache figure-worker mermaid-syntax mermaid-layout mermaid-fit mermaid-types; do
        echo "markdown-figures.sh: $figure_test under $(basename "$runner")"
        "$runner" "tests/$figure_test.mjs" || exit 1
    done
    # Bytecode is quickjs-ng's own, so node has nothing to run here.
    if [ "$runner" = "$qjs" ]; then
        echo "markdown-figures.sh: figure-bytecode under $(basename "$runner")"
        "$runner" tests/figure-bytecode.mjs || exit 1
    fi
    # A checkout path with a space, a percent sign or a literal %20 must not break module resolution or be decoded, so one test runs from a scratch copy at each.
    for spaced_name in "a tree" "50% tree" "a%20b tree"; do
        spaced="$test_root/$spaced_name"
        mkdir -p "$spaced/ui/js" "$spaced/ui/vendor" "$spaced/tests" || exit 1
        cp ui/js/FigureWorker.mjs "$spaced/ui/js/" && cp ui/vendor/mermaid.mjs "$spaced/ui/vendor/" || exit 1
        cp tests/js-runtime.mjs tests/mermaid-corpus.mjs tests/mermaid-svg.mjs tests/mermaid-layout.mjs "$spaced/tests/" || exit 1
        echo "markdown-figures.sh: mermaid-layout from the path '$spaced_name' under $(basename "$runner")"
        "$runner" "$spaced/tests/mermaid-layout.mjs" || exit 1
    done
done

# Under the launcher, the helper says where each bundle came from; a direct qjs run has no launcher and reports nothing.
report_env=(FLEA_FIGURE_REPORT=1)
[ "$jailed" -eq 1 ] && source_expect=(FIG_EXPECT_FROM=source) || source_expect=()
if ! env FLEA_QJS="$qjs" "${report_env[@]}" "${source_expect[@]}" python3 "$test_root/drive.py" "${engine[@]}" "$test_root"; then
    echo "markdown-figures.sh: the helper run failed"
    exit 1
fi
# The same corpus through the bytecode path: the real compile jail builds the cache, then the helper answers the same bytes from it; with no jail the SKIP above already said so.
if [ "$jailed" -eq 1 ]; then
    mkdir -p "$test_root/home" || exit 1
    cached=(env -u FLEA_FIGURE_CACHE HOME="$test_root/home" XDG_CACHE_HOME="$test_root/cache" FLEA_QJS="$qjs")
    # The launcher makes the cache root before it starts a build, so the foreground build is given one too.
    mkdir -p "$test_root/cache/flea/figures" || exit 1
    "${cached[@]}" "$fleabin" --figure-compile || {
        echo "markdown-figures.sh: FAIL the compile jail built no cache"
        exit 1
    }
    ls "$test_root"/cache/flea/figures/*/manifest > /dev/null 2>&1 || {
        echo "markdown-figures.sh: FAIL no verified bytecode directory after the compile"
        exit 1
    }
    echo "PASS the compile jail built a bytecode directory"
    if ! env "${report_env[@]}" FIG_EXPECT_FROM=bytecode FIG_TAG=bytecode python3 "$test_root/drive.py" "${cached[@]}" "$fleabin" --figure-helper "$test_root"; then
        echo "markdown-figures.sh: the bytecode helper run failed"
        exit 1
    fi
    # The bytecode leg's own assertion must have teeth: a helper that ran from source, which answers the same bytes, is refused by it.
    if env FLEA_QJS="$qjs" "${report_env[@]}" FIG_EXPECT_FROM=bytecode FIG_TAG=control python3 "$test_root/drive.py" "${engine[@]}" "$test_root" > "$test_root/control.log" 2>&1; then
        echo "markdown-figures.sh: FAIL a helper that ran from source passed the bytecode leg's assertion"
        exit 1
    fi
    grep -q 'FAIL the helper loaded math and mermaid from bytecode' "$test_root/control.log" || {
        echo "markdown-figures.sh: FAIL the control run failed for another reason than the load report"
        exit 1
    }
    echo "PASS the bytecode leg refuses a helper that answered from source"
    cmp -s "$test_root/answers-source.txt" "$test_root/answers-bytecode.txt" || {
        echo "markdown-figures.sh: FAIL the bytecode path answered other bytes than the source path"
        exit 1
    }
    echo "PASS the bytecode path answers the source path's bytes for the corpus"
fi

# A missing engine refuses exactly, with both sandbox tools present on a controlled PATH.
mkdir -p "$test_root/sandbox-tools" "$test_root/no-sandbox" || exit 1
for tool in bwrap prlimit; do
    tool_path=$(command -v "$tool") || {
        echo "markdown-figures.sh: FAIL missing required tool $tool"
        exit 1
    }
    ln -sf "$tool_path" "$test_root/sandbox-tools/$tool" || exit 1
done
PATH="$test_root/sandbox-tools" FLEA_QJS="$test_root/no-such-qjs" "$fleabin" --figure-helper < /dev/null > "$test_root/missing-qjs.stdout" 2> "$test_root/missing-qjs.stderr"
missing_rc=$?
[ "$missing_rc" -eq 127 ] || {
    echo "markdown-figures.sh: FAIL missing qjs exited $missing_rc, want 127"
    exit 1
}
missing_expected="flea: the figure helper needs quickjs-ng at $test_root/no-such-qjs, and it is missing"
printf '%s\n' "$missing_expected" > "$test_root/missing-qjs.expected"
if [ -s "$test_root/missing-qjs.stdout" ] || ! cmp -s "$test_root/missing-qjs.expected" "$test_root/missing-qjs.stderr"; then
    echo "markdown-figures.sh: FAIL missing qjs did not print the exact refusal on stderr"
    exit 1
fi
echo "PASS $missing_expected (exit 127)"

# The missing sandbox has its own refusal branch, with a present engine.
PATH="$test_root/no-sandbox" FLEA_QJS="$qjs" "$fleabin" --figure-helper < /dev/null > "$test_root/missing-sandbox.stdout" 2> "$test_root/missing-sandbox.stderr"
sandbox_rc=$?
[ "$sandbox_rc" -eq 127 ] || {
    echo "markdown-figures.sh: FAIL missing sandbox exited $sandbox_rc, want 127"
    exit 1
}
sandbox_expected="flea: the figure helper needs bwrap and prlimit, and one of them is missing"
printf '%s\n' "$sandbox_expected" > "$test_root/missing-sandbox.expected"
if [ -s "$test_root/missing-sandbox.stdout" ] || ! cmp -s "$test_root/missing-sandbox.expected" "$test_root/missing-sandbox.stderr"; then
    echo "markdown-figures.sh: FAIL missing sandbox did not print the exact refusal on stderr"
    exit 1
fi
echo "PASS $sandbox_expected (exit 127)"

# Byte identity against node, the engine the bundles were built for. Loud skip when absent.
if command -v node >/dev/null; then
# Build identity imports as file URLs so checkout punctuation cannot affect substitution or module resolution.
identity_root=$(python3 -c 'import pathlib
import sys
print(pathlib.Path(sys.argv[1]).as_uri())' "$PWD") || exit 1
{
printf 'import { renderFigure } from "%s/ui/js/FigureWorker.mjs";\n' "$identity_root"
printf 'import { texToSvg } from "%s/ui/vendor/math.mjs";\n' "$identity_root"
printf 'import { mermaidToSvg } from "%s/ui/vendor/mermaid.mjs";\n' "$identity_root"
cat <<'EOF'
import { readFileSync, writeFileSync } from "node:fs";
const theme = JSON.parse(readFileSync(process.argv[2], "utf8"));
const frac = renderFigure("math", "\\frac{a}{b}", true, theme, { texToSvg });
let flow = renderFigure("mermaid", "flowchart TD\n    A --> B", true, theme, { mermaidToSvg });
if (flow && flow.then)
    flow = await flow;
writeFileSync(process.argv[3], JSON.stringify({ frac, flow }));
EOF
} > "$test_root/identity.mjs"
node "$test_root/identity.mjs" "$test_root/node-theme.json" "$test_root/node-actual.json" || {
    echo "markdown-figures.sh: FAIL node could not render"
    exit 1
}
python3 - "$test_root/node-expected.json" "$test_root/node-actual.json" <<'EOF' || {
import json, sys
want = json.load(open(sys.argv[1]))
got = json.load(open(sys.argv[2]))
assert want == got, "qjs and node disagree on rendered bytes"
print("PASS qjs renders the bundles byte-identical to node")
EOF
    echo "markdown-figures.sh: FAIL qjs and node disagree on rendered bytes"
    exit 1
}

else
    echo "markdown-figures.sh: SKIP node is absent, so the byte-identity check did not run"
fi

echo "MARKDOWN_FIGURES DONE failures=0"
