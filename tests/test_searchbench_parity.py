"""Offline contracts for the current search benchmark harness."""
import json
from pathlib import Path
import subprocess
import sys
import unittest

REPO = Path(__file__).resolve().parents[1]
BENCH = REPO / 'tools/flea-searchbench'
sys.path[:0] = [str(BENCH), str(BENCH / 'engine')]

import accuracy
import campaign
import metrics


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
                    'fff': ('v0.9.6', '00999514be020a3b5236131849c85206681cbf72'),
                    'fsearch': ('0.3.2', '4113a5bb44f2217ebba53658ba19a1efa764bf21')}
        build_pins = dict(row.split('\t') for row in (BENCH / 'engine/rival-pins.tsv').read_text().splitlines())
        for name, (tag, commit) in expected.items():
            self.assertEqual((pins[name]['version'], pins[name]['commit'], build_pins[name]), (tag, commit, commit))
        self.assertNotIn('fsearch_database_index_event.c',
                         (BENCH / 'engine/fsearch-driver/sources.txt').read_text().splitlines())

    def test_host_and_candidate_source(self):
        self.assertTrue(campaign.host_allowed('minipc'))
        self.assertTrue(campaign.host_allowed('minipc-flea'))
        self.assertTrue(campaign.host_allowed('ultra-36'))
        self.assertFalse(campaign.host_allowed('other'))
        for path in ['campaign.py', 'artifacts.py', 'build-stage.py', 'stage.rs', 'engine/build.sh']:
            self.assertNotIn('0ebbcffae', (BENCH / path).read_text())
        build = (BENCH / 'build-stage.py').read_text()
        self.assertNotIn('lock.write_text', build)
        self.assertIn("'--bin', 'flea'", build)
        self.assertNotIn('git_lock_packages', (BENCH / 'engine/build.sh').read_text())

    def test_accuracy_floor_accepts_complete_receipt_and_rejects_regression(self):
        overall = dict(accuracy.FLOORS, count=86, zero_misses=0)
        hidden = {'flea': {'count': 6, 'zero_misses': 5}, 'flea_hidden_on': {'count': 6, 'hit1_pct': 100}}
        category = {key: {'flea': {'count': count, 'hit1_pct': 100}} for key, count in [
            ('05_subseq_fuzzy', 8), ('06_typo_1char', 9), ('10_multi_token', 6),
        ]}
        result = {
            'summary': {'overall_main': {'flea': overall}, 'by_corpus': {'hidden-micro': hidden},
                        'by_category': category},
            'incremental': {'inc_1m_render_frame': {'flea': {'steps': [{'step': 'ren', 'rank': 1}]}}},
        }
        self.assertTrue(accuracy.verdict(result)['passed'])
        overall.update(hit10_pct=96.4, zero_misses=1)
        failed = accuracy.verdict(result)
        self.assertFalse(failed['passed'])
        self.assertIn('hit10_pct', failed['failures'])



if __name__ == '__main__':
    unittest.main()
