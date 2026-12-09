"""Run the golden-query evaluator against the same verified campaign binaries."""
import json
import math
import subprocess
import sys

from artifacts import digest

FLOORS = {'hit1_pct': 83.7, 'hit5_pct': 96.5, 'hit10_pct': 96.5, 'mrr10': 0.8903, 'ndcg10': 0.9079}
ENGINES = ['flea', 'nd', 'fff', 'fsearch']


def verdict(data):
    overall = data['summary']['overall_main']['flea']
    issues = [name for name, floor in FLOORS.items()
              if type(overall.get(name)) not in {int, float} or not math.isfinite(overall[name]) or overall[name] < floor]
    if overall.get('count') != 86 or overall.get('zero_misses') != 0:
        issues.append('expected 86 main queries with no zero-result misses')
    by_category = data['summary']['by_category']
    for name, count in [('05_subseq_fuzzy', 8), ('06_typo_1char', 9), ('10_multi_token', 6)]:
        metric = by_category.get(name, {}).get('flea', {})
        if metric.get('count') != count or metric.get('hit1_pct') != 100:
            issues.append(name)
    hidden = data['summary']['by_corpus']['hidden-micro']
    if (hidden['flea']['count'], hidden['flea']['zero_misses'],
            hidden['flea_hidden_on']['count'], hidden['flea_hidden_on']['hit1_pct']) != (6, 5, 6, 100):
        issues.append('hidden visibility toggle')
    steps = data['incremental']['inc_1m_render_frame']['flea']['steps']
    if not any(step['step'] == 'ren' and step['rank'] == 1 for step in steps):
        issues.append('render_frame rank at ren')
    return dict(passed=not issues, failures=issues, flea=overall)


def run_gate(args, output, cpus):
    evaluator = args.accuracy_gate.resolve()
    queries = (args.accuracy_queries or evaluator.with_name('queries.json')).resolve()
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
    return dict(evidence, **verdict(json.loads(receipt.read_text())), report=receipt.name)
