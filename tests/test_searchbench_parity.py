"""Offline contracts for the current search benchmark harness."""
import contextlib
import io
from itertools import chain, repeat
import json
import os
from pathlib import Path
import re
import subprocess
import sys
import tempfile
from types import SimpleNamespace
import unittest
from unittest.mock import Mock, patch

REPO = Path(__file__).resolve().parents[1]
BENCH = REPO / 'tools/flea-searchbench'
sys.path[:0] = [str(BENCH), str(BENCH / 'engine')]

import accuracy
import artifacts
import campaign
import engines
import metrics
import runner


def timed_engine(root):
    engine = Mock(name='timed Engine')
    engine.name = 'flea'
    engine.state = root
    engine.process.pid = 123
    engine.native_priors = engine.prior_load = None
    engine.stale_replies = 0
    engine.open.return_value = dict(indexed=1, observed_ms=1, native_ms=1, details={'n': 1},
                                    memory={'pss': 1024, 'rss': 2048})
    engine.baseline_memory = {'pss': 512, 'rss': 1024}
    engine.query.return_value = engine.finish_query.return_value = dict(
        paths=['alpha'], n=1, full_ms=1, comparable_core_ms=1)
    engine.startup.return_value = dict(engine.query.return_value, first_ms=1, partial_answers=0)
    engine.ready = {'n': 1}
    engine.ping.return_value = engine.empty_window.return_value = 1
    engine.audit.return_value = [(b'alpha', 'f')]
    engine.audit_rank.return_value = {'rank': 1}
    engine.close_search.return_value = (512, 1)
    engine.close.return_value = {'exit_code': 0, 'cpu_ms': 0}
    return engine


class SearchbenchParity(unittest.TestCase):
    def test_metrics_patch_applies(self):
        result = subprocess.run(['git', 'apply', '--check', str(BENCH / 'engine/flea-metrics.patch')],
                                cwd=REPO, text=True, capture_output=True)
        self.assertEqual(result.returncode, 0, result.stderr)

    def test_settled_percentiles_and_memory(self):
        self.assertEqual(metrics.latency_metrics(list(range(1, 101)), 'query'), {
            'query_p50_ms': 50.5, 'query_p90_ms': 90, 'query_p95_ms': 95, 'query_p99_ms': 99,
        })
        self.assertEqual(metrics.latency_metrics([], 'query'), {})
        mib = 1024 ** 2
        self.assertEqual(metrics.memory_lifecycle(2 * mib, 3 * mib, 4 * mib, mib), {
            'indexed_pss_mib': 2, 'post_query_pss_mib': 3, 'peak_hwm_mib': 4, 'after_close_pss_mib': 1,
        })
        self.assertIsNone(metrics.memory_lifecycle(mib, mib, mib, None)['after_close_pss_mib'])

    def test_current_rival_inputs(self):
        pins = json.loads((BENCH / 'upstream-inputs.json').read_text())['rivals']
        expected = {'fsearch-nd': ('v0.2.2', '4bc11cef48db33c45cff6578037cadb3a22bdd91'),
                    'fff': ('v0.12.1', 'a0ad633f6a2657752dab89b4819249a3115faaf6'),
                    'fsearch': ('0.3.3', '426fd883b616ae1661c31bb0fd435d2e01756e43')}
        # Sample input: fff<TAB>a0ad633f6a2657752dab89b4819249a3115faaf6
        build_pins = dict(row.split('\t') for row in (BENCH / 'engine/rival-pins.tsv').read_text().splitlines())
        for name, (tag, commit) in expected.items():
            self.assertEqual((pins[name]['version'], pins[name]['commit'], build_pins[name]), (tag, commit, commit))
        self.assertIn('fsearch_database_index_event.c',
                      (BENCH / 'engine/fsearch-driver/sources.txt').read_text().splitlines())

    def test_timing_hosts(self):
        self.assertTrue(campaign.host_allowed('minipc'))
        self.assertTrue(campaign.host_allowed('minipc-flea'))
        self.assertTrue(campaign.host_allowed('ultra-36'))
        self.assertFalse(campaign.host_allowed('other'))

    def test_stage_build_uses_selected_archive_and_original_lock(self):
        builder = campaign.imported('build_stage_parity', BENCH / 'build-stage.py')
        patched = [line[6:] for line in (BENCH / 'engine/flea-metrics.patch').read_text().splitlines()
                   if line.startswith('+++ b/')]
        needed = sorted({'Cargo.toml', 'Cargo.lock', 'src/main.rs', 'src/backend/mod.rs',
                         'src/backend/searchwalk.rs', *patched})
        original_run = subprocess.run

        def git_ok(repo, *args):
            return original_run(
                ['git', '-C', str(repo), *args],
                check=True, capture_output=True, text=True,
                env={**os.environ, 'GIT_AUTHOR_NAME': 'Test', 'GIT_AUTHOR_EMAIL': 'test@example.invalid',
                     'GIT_COMMITTER_NAME': 'Test', 'GIT_COMMITTER_EMAIL': 'test@example.invalid'},
            ).stdout.strip()

        with tempfile.TemporaryDirectory() as path:
            base = Path(path)
            temp_repo = base / 'repo'
            build_root = base / 'build'
            temp_repo.mkdir()
            build_root.mkdir()
            (build_root / '.findbench-root').touch()
            git_ok(temp_repo, 'init', '-q')
            for rel in needed:
                dst = temp_repo / rel
                dst.parent.mkdir(parents=True, exist_ok=True)
                dst.write_bytes((REPO / rel).read_bytes())
            manifest = (temp_repo / 'Cargo.toml').read_bytes() + b'\n# selected-rev-manifest\n'
            lock = (temp_repo / 'Cargo.lock').read_bytes() + b'\n# selected-rev-lock\n'
            (temp_repo / 'Cargo.toml').write_bytes(manifest)
            (temp_repo / 'Cargo.lock').write_bytes(lock)
            git_ok(temp_repo, 'add', '.')
            git_ok(temp_repo, 'commit', '-q', '-m', 'selected revision')
            commit = git_ok(temp_repo, 'rev-parse', 'HEAD')
            (temp_repo / 'Cargo.toml').write_bytes(manifest + b'# newer-head-manifest\n')
            (temp_repo / 'Cargo.lock').write_bytes(lock + b'# newer-head-lock\n')
            git_ok(temp_repo, 'add', 'Cargo.toml', 'Cargo.lock')
            git_ok(temp_repo, 'commit', '-q', '-m', 'newer head')
            head_commit = git_ok(temp_repo, 'rev-parse', 'HEAD')
            self.assertNotEqual(commit, head_commit)

            def fake_compile(command, **kwargs):
                if command[0] == 'git':
                    return original_run(command, **kwargs)
                self.assertEqual(command[:-1], [
                    'cargo', 'build', '--locked', '--offline', '--release', '--bin', 'flea', '--target-dir',
                ])
                source = kwargs['cwd']
                self.assertEqual((source / 'Cargo.lock').read_bytes(), lock)
                self.assertEqual((source / 'Cargo.toml').read_bytes(), manifest)
                binary = Path(command[-1]) / 'release/flea'
                binary.parent.mkdir(parents=True)
                binary.write_bytes(b'stage binary')

            with patch.object(builder.subprocess, 'run', side_effect=fake_compile):
                identity = builder.build(temp_repo, build_root, commit)
            self.assertEqual(identity['commit'], commit)
            self.assertEqual(artifacts.candidate(Path(identity['binary']), commit), identity)
            with self.assertRaisesRegex(ValueError, 'candidate binary identity differs'):
                artifacts.candidate(Path(identity['binary']), '0' * 40)

    def assert_audited_before_close(self, engine, order, rank_audits):
        events = [entry[0] for entry in order.mock_calls
                  if entry[0] in ('open', 'memory', 'peak', 'audit', 'audit_rank', 'verify_head', 'close_search')]
        self.assertEqual(events[:4], ['open', 'memory', 'peak', 'audit'])
        self.assertEqual(events[4:4 + 2 * rank_audits], ['audit_rank', 'verify_head'] * rank_audits)
        self.assertEqual(events[-1], 'close_search')
        engine.open.assert_called_once_with()
        engine.close_search.assert_called_once()

    def track_samples(self, engine):
        order = Mock()
        for name in ('open', 'audit', 'audit_rank', 'verify_head', 'close_search'):
            order.attach_mock(getattr(engine, name), name)
        order.memory.return_value = {'pss': 2048, 'rss': 4096}
        order.peak.return_value = 8192
        return order

    def test_campaign_audits_timed_index_before_close(self):
        with tempfile.TemporaryDirectory() as path:
            root = Path(path)
            (root / '.findbench-root').touch()
            tree = root / 'tree'
            tree.mkdir()
            (tree / 'alpha').touch()
            engine, startup = timed_engine(root), timed_engine(root)
            order = self.track_samples(engine)
            fixture = dict(tree=tree, queries=[('exact', 'alpha', 'alpha')], info={'entries': 1})
            args = SimpleNamespace(engine_build=tree, cache='warm', run_output=tree)
            with patch.multiple(engines, Engine=Mock(side_effect=[engine, startup]),
                                process_memory=order.memory, peak_memory=order.peak):
                sample = metrics.collect_engine(args, root, fixture, [0], 'flea/native', None)
            self.assert_audited_before_close(engine, order, 1)
            startup.audit.assert_called_once_with()
            startup.audit_rank.assert_called_once_with('alpha', 'alpha', 1 + metrics.AUDIT_RANK_HEADROOM)
            startup.verify_head.assert_called_once_with(
                startup.startup.return_value, startup.audit_rank.return_value)
            self.assertTrue(sample['eligible'])
            self.assertTrue(sample['quality_pass'])
            self.assertEqual(sample['coverage_exact'], 1)
            self.assertEqual(sample['after_close_pss_bytes'], 512)

    def test_startup_audit_gates_eligibility_and_quality(self):
        with tempfile.TemporaryDirectory() as path:
            root = Path(path)
            (root / '.findbench-root').touch()
            tree = root / 'tree'
            tree.mkdir()
            (tree / 'alpha').touch()
            engine, startup = timed_engine(root), timed_engine(root)
            startup.startup.return_value = dict(
                paths=[], n=0, full_ms=1, first_ms=None, comparable_core_ms=1, partial_answers=0)
            startup.audit.return_value = []
            order = self.track_samples(engine)
            fixture = dict(tree=tree, queries=[('exact', 'alpha', 'alpha')], info={'entries': 1})
            args = SimpleNamespace(engine_build=tree, cache='warm', run_output=tree)
            with patch.multiple(engines, Engine=Mock(side_effect=[engine, startup]),
                                process_memory=order.memory, peak_memory=order.peak):
                sample = metrics.collect_engine(args, root, fixture, [0], 'flea/native', None)
            self.assertFalse(sample['eligible'])
            self.assertFalse(sample['quality_pass'])
            self.assertEqual(sample['coverage_exact'], 0)
            self.assertIsNotNone(sample['startup_audit']['quality_error'])

    def test_startup_head_inconsistency_blocks_eligibility(self):
        with tempfile.TemporaryDirectory() as path:
            root = Path(path)
            (root / '.findbench-root').touch()
            tree = root / 'tree'
            tree.mkdir()
            (tree / 'alpha').touch()
            engine, startup = timed_engine(root), timed_engine(root)
            startup.startup.return_value = dict(
                paths=['beta', 'alpha'], n=2, full_ms=1, first_ms=1, comparable_core_ms=1, partial_answers=0)
            startup.audit_rank.return_value = {'rank': 1}
            order = self.track_samples(engine)
            fixture = dict(tree=tree, queries=[('exact', 'alpha', 'alpha')], info={'entries': 1})
            args = SimpleNamespace(engine_build=tree, cache='warm', run_output=tree)
            with patch.multiple(engines, Engine=Mock(side_effect=[engine, startup]),
                                process_memory=order.memory, peak_memory=order.peak):
                sample = metrics.collect_engine(args, root, fixture, [0], 'flea/native', None)
            self.assertEqual(sample['coverage_exact'], 1)
            self.assertFalse(sample['startup_audit']['head_consistent'])
            self.assertFalse(sample['eligible'])

    def test_contents_rg_flags_match_flea_worker(self):
        worker_src = (REPO / 'src/backend/contentsworker.rs').read_text()
        start = worker_src.index('fn argv(')
        end = worker_src.index('if ask.hidden', start)
        worker_head = worker_src[start:end]
        # Sample inputs: "--no-config".into(), format!("--threads={threads}"),
        worker_flags = tuple(re.findall(r'"(--[^"]+)"', worker_head))
        for cpus, threads in ((1, 1), (2, 2), (4, 4), (16, 4)):
            argv = metrics.contents_rg_argv(Path('/usr/bin/rg'), 'needle', range(cpus))
            sep = argv.index('--')
            bench_flags = tuple(argv[4:sep])
            self.assertEqual(bench_flags, tuple(flag.format(threads=threads) for flag in worker_flags))
            self.assertIn(f'--threads={threads}', bench_flags)

    def test_runner_audits_timed_index_before_cancellation_close(self):
        with tempfile.TemporaryDirectory() as path:
            root = Path(path)
            (root / '.findbench-root').touch()
            tree = root / 'tree'
            tree.mkdir()
            (tree / 'alpha').touch()
            engine = timed_engine(root)
            other = timed_engine(root)
            other.process.pid += 1
            selected = chain([engine], repeat(other))
            order = self.track_samples(engine)
            rows = Mock(blocked=False)
            fixture = root, tree, [('exact', 'alpha', 'alpha')], {'entries': 1}
            argv = ['runner.py', '--build', path, '--output', path, '--fixtures', '1', '--runs', '5']
            clean_env = {k: v for k, v in os.environ.items() if k != 'FINDBENCH_CONFIGS'}
            with patch.dict(os.environ, clean_env, clear=True), patch.object(sys, 'argv', argv), contextlib.redirect_stdout(io.StringIO()), patch.multiple(
                runner, Engine=Mock(side_effect=selected), Measurements=Mock(return_value=rows),
                CONFIGURATIONS=[('flea', 'native')], run_controls=Mock(), prepare=Mock(), synthetic=Mock(return_value=fixture),
                cpu_ticks=Mock(return_value=0), process_cpu_ns=Mock(return_value=0),
                process_memory=lambda pid: order.memory(pid) if pid == engine.process.pid else order.memory.return_value,
                peak_memory=lambda pid: order.peak(pid) if pid == engine.process.pid else order.peak.return_value,
                record_query=Mock(),
                update_probe=Mock(), event_probe=Mock(), build_cancel_probe=Mock(),
            ), patch.object(runner.os, 'sched_setaffinity'), patch.object(runner.os, 'sched_getaffinity', return_value={0, 1}):
                self.assertEqual(runner.main(), 0)
            rows.invalidate.assert_not_called()
            self.assert_audited_before_close(engine, order, 6)
            engine.close_search.assert_called_once_with(cancel=True, sample_memory=True)

    def test_findbench_configs_selection_and_validation(self):
        all_configs = list(runner.CONFIGURATIONS)
        self.assertEqual(runner.selected_configurations(None), all_configs)
        self.assertEqual(runner.selected_configurations('   '), all_configs)
        self.assertEqual(
            runner.selected_configurations('flea/native, fff/bare , flea/native'),
            [('flea', 'native'), ('fff', 'bare')],
        )
        with self.assertRaisesRegex(SystemExit, 'unknown FINDBENCH_CONFIGS entry'):
            runner.selected_configurations('flea/native,bogus/profile')
        with self.assertRaisesRegex(SystemExit, 'selected no configurations'):
            runner.selected_configurations(' , , ')
        with tempfile.TemporaryDirectory() as path:
            root = Path(path)
            (root / '.findbench-root').touch()
            tree = root / 'tree'
            tree.mkdir()
            (tree / 'alpha').touch()
            seen = []

            def fake_engine(name, profile, *args, **kwargs):
                seen.append((name, profile))
                return timed_engine(root)

            controls = Mock()
            argv = ['runner.py', '--build', path, '--output', path, '--fixtures', '1', '--runs', '5']
            with patch.dict(os.environ, {'FINDBENCH_CONFIGS': 'bogus/nope'}), patch.object(sys, 'argv', argv), patch.object(
                runner, 'run_controls', controls
            ):
                with self.assertRaisesRegex(SystemExit, 'unknown FINDBENCH_CONFIGS entry'):
                    runner.main()
            controls.assert_not_called()

            fixture = root, tree, [('exact', 'alpha', 'alpha')], {'entries': 1}
            rows = Mock(blocked=False)
            with patch.dict(os.environ, {'FINDBENCH_CONFIGS': 'flea/native,fsearch-nd/linux-core,flea/native'}), patch.object(
                sys, 'argv', argv
            ), contextlib.redirect_stdout(io.StringIO()), patch.multiple(
                runner, Engine=Mock(side_effect=fake_engine), Measurements=Mock(return_value=rows),
                run_controls=Mock(), prepare=Mock(), synthetic=Mock(return_value=fixture),
                cpu_ticks=Mock(return_value=0), process_cpu_ns=Mock(return_value=0),
                process_memory=Mock(return_value=(1, 1)), peak_memory=Mock(return_value=1),
                record_query=Mock(), update_probe=Mock(), event_probe=Mock(), build_cancel_probe=Mock(),
            ), patch.object(runner.os, 'sched_setaffinity'), patch.object(runner.os, 'sched_getaffinity', return_value={0, 1}):
                self.assertEqual(runner.main(), 0)
            self.assertEqual(set(seen), {('flea', 'native'), ('fsearch-nd', 'linux-core')})
            env_doc = json.loads((root / 'environment.json').read_text())
            self.assertEqual(env_doc['configurations'], ['flea/native', 'fsearch-nd/linux-core'])

    def test_accuracy_floor_accepts_complete_receipt_and_rejects_regression(self):
        suite = {
            'queries': [
                {'category': '05_subseq_fuzzy', 'corpus': '1000000'},
                {'category': '05_subseq_fuzzy', 'corpus': 'flea-source'},
                {'category': '14_hidden', 'corpus': 'hidden-micro', 'targets': {'hidden_dir/inside.rs': 3}},
                {'category': '14_hidden', 'corpus': 'hidden-micro', 'targets': {'visible_note.txt': 3}},
            ],
            'incremental': [{'id': 'inc_1m_render_frame', 'steps': ['ren']}],
        }
        overall = dict(accuracy.FLOORS, count=2, zero_misses=0)
        hidden = {'flea': {'count': 2, 'zero_misses': 1}, 'flea_hidden_on': {'count': 2, 'hit1_pct': 100}}
        category = {'05_subseq_fuzzy': {'flea': {'count': 2, 'hit1_pct': 100}}}
        result = {
            'summary': {'overall_main': {'flea': overall}, 'by_corpus': {'hidden-micro': hidden},
                        'by_category': category},
            'incremental': {'inc_1m_render_frame': {'flea': {'steps': [{'step': 'ren', 'rank': 1}]}}},
        }
        self.assertTrue(accuracy.verdict(result, suite)['passed'])
        overall.update(hit10_pct=96.4, count=1)
        hidden['flea']['zero_misses'] = 0
        failed = accuracy.verdict(result, suite)
        self.assertFalse(failed['passed'])
        self.assertIn('hit10_pct', failed['failures'])
        self.assertIn('expected 2 main queries with no zero-result misses', failed['failures'])
        self.assertIn('hidden visibility toggle', failed['failures'])


if __name__ == '__main__':
    unittest.main()
