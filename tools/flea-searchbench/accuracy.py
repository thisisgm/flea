"""Run the golden-query evaluator against the same verified campaign binaries."""
from collections import Counter
import json
import math
from pathlib import PurePosixPath
import subprocess
import sys

from artifacts import digest

FLOORS = {'hit1_pct': 83.7, 'hit5_pct': 96.5, 'hit10_pct': 96.5, 'mrr10': 0.8903, 'ndcg10': 0.9079}
ENGINES = ['flea', 'nd', 'fff', 'fsearch']
MAIN_CORPORA = {'flea-source', '1000000'}
PERFECT_CATEGORIES = ('05_subseq_fuzzy', '06_typo_1char', '10_multi_token')
HIDDEN_CORPUS = 'hidden-micro'
HIDDEN_BY_LIST = {'secret_by_dothidden.txt', 'hidden_dir'}
PERFECT_HIT1_PCT = 100
RENDER_FRAME_SEQUENCE = 'inc_1m_render_frame'
RENDER_FRAME_PREFIX = 'ren'


def hidden_target(path):
    return any(part.startswith('.') or part in HIDDEN_BY_LIST for part in PurePosixPath(path).parts)


def verdict(data, suite):
    summary = data['summary']
    overall = summary['overall_main']['flea']
    categories = Counter(q['category'] for q in suite['queries'] if q['corpus'] in MAIN_CORPORA)
    expected_count = sum(categories.values())
    issues = [name for name, floor in FLOORS.items()
              if type(overall.get(name)) not in {int, float} or not math.isfinite(overall[name]) or overall[name] < floor]
    if not expected_count:
        issues.append('suite must contain main queries')
    elif overall.get('count') != expected_count or overall.get('zero_misses') != 0:
        issues.append(f'expected {expected_count} main queries with no zero-result misses')
    for name in PERFECT_CATEGORIES:
        metric = summary['by_category'].get(name, {}).get('flea', {})
        if categories[name] and (metric.get('count') != categories[name] or metric.get('hit1_pct') != PERFECT_HIT1_PCT):
            issues.append(name)
    hidden_queries = [q for q in suite['queries'] if q['corpus'] == HIDDEN_CORPUS]
    if hidden_queries:
        expected_misses = 0
        for query in hidden_queries:
            targets = [path for path, grade in query.get('targets', {}).items() if grade > 0]
            expected_misses += bool(targets) and all(hidden_target(path) for path in targets)
        hidden = summary['by_corpus'].get(HIDDEN_CORPUS, {})
        off, on = hidden.get('flea', {}), hidden.get('flea_hidden_on', {})
        if (off.get('count') != len(hidden_queries) or off.get('zero_misses') != expected_misses
                or on.get('count') != len(hidden_queries) or on.get('hit1_pct') != PERFECT_HIT1_PCT):
            issues.append('hidden visibility toggle')
    if any(seq['id'] == RENDER_FRAME_SEQUENCE and RENDER_FRAME_PREFIX in seq['steps']
           for seq in suite.get('incremental', [])):
        steps = data.get('incremental', {}).get(RENDER_FRAME_SEQUENCE, {}).get('flea', {}).get('steps', [])
        if not any(step['step'] == RENDER_FRAME_PREFIX and step['rank'] == 1 for step in steps):
            issues.append(f'render_frame rank at {RENDER_FRAME_PREFIX}')
    return dict(passed=not issues, failures=issues, flea=overall)


def run_gate(args, output, cpus):
    evaluator = args.accuracy_gate.resolve()
    queries = (args.accuracy_queries or evaluator.with_name('queries.json')).resolve()
    suite = json.loads(queries.read_text())
    state = output / 'accuracy-state'
    state.mkdir()
    bins = state / 'bins'
    bins.mkdir()
    binaries = {'flea': args.flea_bin}
    for driver in ('fsearch-nd-driver', 'fff-driver', 'fsearch-driver'):
        binaries[driver] = args.engine_build / 'target/release' / driver
    for name, binary in binaries.items():
        (bins / name).symlink_to(binary.resolve())
    receipt = output / 'accuracy.json'
    command = [sys.executable, '-B', str(evaluator), '--bins', str(bins), '--queries', str(queries),
               '--corpora', str(args.corpus_root.resolve()), '--work-dir', str(state),
               '--cpus', ','.join(map(str, cpus)), '--engines', ','.join(ENGINES), '--out', str(receipt)]
    evidence = dict(evaluator_sha256=digest(evaluator), queries_sha256=digest(queries),
                    binaries={name: digest(path) for name, path in binaries.items()})
    with (output / 'accuracy.log').open('x') as log:
        completed = subprocess.run(command, stdout=log, stderr=subprocess.STDOUT, timeout=3600)
    if completed.returncode:
        return dict(evidence, passed=False, failures=[f'evaluator exited {completed.returncode}'])
    return dict(evidence, **verdict(json.loads(receipt.read_text()), suite), report=receipt.name)
