from pathlib import Path
import sys
import unittest

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
import quality_gate as gate

WORKFLOW = Path(__file__).resolve().parents[2] / '.github/workflows/quality.yml'


class QualityGateTests(unittest.TestCase):
    def setUp(self):
        self.workflow = WORKFLOW.read_text()
        self.expected = gate.declared_dependencies(self.workflow)
        self.results = {name: 'skipped' if name == 'dsh-integration' else 'success'
                        for name in self.expected}

    def test_complete_checks_succeed_for_pull_request_and_all_dispatch(self):
        for suite in ('', 'all'):
            for interaction in ('', 'all'):
                self.assertEqual(gate.evaluate(self.results, self.expected, suite, interaction), (True, {}))

    def test_fail_cancel_or_unexpected_skip_blocks_complete_gate(self):
        for state in ('failure', 'cancelled', 'skipped'):
            with self.subTest(state=state):
                results = dict(self.results, gui=state)
                self.assertEqual(gate.evaluate(results, self.expected), (True, {'gui': state}))

    def test_release_reuse_only_allows_the_two_known_frontend_skips(self):
        results = dict(self.results, frontend='skipped', **{'session-attention-unit': 'skipped'})
        self.assertTrue(gate.evaluate(results, self.expected)[1])
        self.assertEqual(gate.evaluate(results, self.expected, reuse_frontend=True), (True, {}))
        results['gui'] = 'skipped'
        self.assertEqual(gate.evaluate(results, self.expected, reuse_frontend=True)[1], {'gui': 'skipped'})

    def test_focused_suites_and_interaction_scopes_use_successful_diagnostic_context(self):
        for suite, interaction in [('gui', 'all'), ('node', ''), ('all', 'settings'), ('', 'dsh')]:
            with self.subTest(suite=suite, interaction=interaction):
                results = {name: 'skipped' for name in self.expected}
                results['gui'] = 'success'
                self.assertEqual(gate.evaluate(results, self.expected, suite, interaction), (False, {}))
                results['gui'] = 'failure'
                self.assertEqual(gate.evaluate(results, self.expected, suite, interaction), (False, {'gui': 'failure'}))

    def test_future_jobs_omitted_from_aggregate_needs_fail_shut(self):
        workflow = self.workflow + '\n  new-platform-guard:\n    runs-on: ubuntu-24.04\n'
        with self.assertRaisesRegex(ValueError, 'new-platform-guard'):
            gate.evaluate(self.results, gate.declared_dependencies(workflow))

    def test_remote_execution_preserves_the_complete_gate_and_propagates_failure(self):
        results = {name: 'success' if name in {'route', 'remote-build'} else 'skipped' for name in self.expected}
        self.assertEqual(gate.evaluate(results, self.expected, remote=True), (True, {}))
        for state in ('failure', 'cancelled', 'skipped'):
            results['remote-build'] = state
            self.assertEqual(gate.evaluate(results, self.expected, remote=True)[1], {'remote-build': state})

    def test_current_aggregate_needs_covers_every_declared_job(self):
        import re
        block = self.workflow.split('  quality-gate:\n', 1)[1]
        needs = re.search(r'^    needs: \[([^\]]+)\]$', block, re.MULTILINE)
        self.assertIsNotNone(needs, 'Keep explicit aggregate dependencies reviewable')
        self.assertEqual({name.strip() for name in needs.group(1).split(',')}, self.expected)

    def test_evidence_retry_keeps_a_terminal_upload_failure_required(self):
        import re
        root = WORKFLOW.parent
        for filename, names in [('quality.yml', ['mac-icon', 'mac-updates', 'ios-native-ui', 'ios-terminal-keyboard']),
                                ('session-execution.yml', ['native-contracts'])]:
            source = (root / filename).read_text()
            for name in names:
                with self.subTest(workflow=filename, job=name):
                    block = re.split(r'^  \S', source.split('  ' + name + ':\n', 1)[1], maxsplit=1, flags=re.M)[0]
                    steps = re.split(r'^      - ', block, flags=re.M)
                    uploads = [step for step in steps if 'uses: actions/upload-artifact@' in step]
                    self.assertEqual(len(uploads), 2)
                    first, retry = uploads
                    self.assertIn('id: upload_evidence\n', first)
                    self.assertIn('continue-on-error: true\n', first)
                    self.assertIn("if: ${{ !cancelled() && steps.upload_evidence.outcome == 'failure' }}", retry)
                    self.assertNotIn('continue-on-error:', retry)
                    self.assertEqual(first.split('with:\n', 1)[1].strip(), retry.split('with:\n', 1)[1].strip())

    def test_keyboard_downloads_the_runtime_bundle_and_review_evidence_is_retained(self):
        lab = self.workflow.split('  developer-lab:\n', 1)[1].split('\n  scripts:', 1)[0]
        self.assertIn('name: developer-lab-runtime\n          path: ${{ runner.temp }}/developer-lab\n          if-no-files-found: error', lab)
        self.assertIn('name: developer-lab-review', lab)
        self.assertIn('${{ runner.temp }}/lab-report', lab)
        keyboard = self.workflow.split('  ios-terminal-keyboard:\n', 1)[1].split('\n  agent:', 1)[0]
        self.assertIn('name: developer-lab-runtime\n          path: ${{ runner.temp }}/terminal-keyboard-lab/developer-lab', keyboard)
        self.assertIn('"$RUNNER_TEMP/terminal-keyboard-lab/developer-lab"', keyboard)
        self.assertNotIn('name: developer-lab-review', keyboard)


if __name__ == '__main__':
    unittest.main()
