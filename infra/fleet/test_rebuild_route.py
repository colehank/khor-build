"""Run the real admission entrypoint with a short-lived test signing key."""
import json
import os
from pathlib import Path
import tempfile
from unittest.mock import patch

from admission import BOT, OWNER, verify_ticket
import prepare_request
import test_ticket


class RebuildRouteTests(test_ticket.SignedRequestTestCase):
    def setUp(self):
        super().setUp()
        self.data.update(pr_author_id=OWNER, pr_repository='colehank/khor',
                         source_ref='refs/pull/7/merge', kind='probe', suite='runtime',
                         scope='desktop', interaction_scope='all')

    def route(self, *, override=None, **fields):
        with tempfile.TemporaryDirectory() as root:
            event = Path(root) / 'event'
            output = Path(root) / 'out'
            data = dict(self.data, **fields)
            values = {key: data[key] for key in ('request_id', 'source_sha', 'source_ref', 'kind',
                                                   'suite', 'scope', 'interaction_scope')}
            values['admission_ticket'] = self.sign(data)
            values.update(override or {})
            event.write_text(json.dumps({'inputs': values}))
            env = {
                'GITHUB_REPOSITORY': 'colehank/khor-build', 'GITHUB_REF': 'refs/heads/main',
                'GITHUB_EVENT_NAME': 'workflow_dispatch', 'GITHUB_ACTOR_ID': str(BOT),
                'GITHUB_SHA': 'b' * 40, 'GITHUB_EVENT_PATH': str(event), 'GITHUB_OUTPUT': str(output),
            }

            def verify(ticket, _public, sha):
                return verify_ticket(ticket, self.public, sha, now=1000)

            with patch.dict(os.environ, env, clear=True), patch.object(prepare_request, 'verify_ticket', verify):
                prepare_request.main()
            return dict(line.split('=', 1) for line in output.read_text().splitlines())['rebuild_macos']

    def test_only_reserved_signed_scope_uses_rebuild_mac(self):
        self.assertEqual(self.route(), 'true')
        self.assertEqual(self.route(source_ref='refs/heads/rebuild'), 'true')
        for change in ({'kind': 'quality'}, {'kind': 'release'}, {'suite': 'all'},
                       {'scope': 'all'}, {'interaction_scope': 'settings'},
                       {'suite': 'all', 'scope': 'all', 'source_ref': 'refs/heads/main'}):
            with self.subTest(change=change):
                self.assertEqual(self.route(**change), 'false')

    def test_mismatched_inputs_and_missing_provenance_are_rejected(self):
        for key in ('source_ref', 'suite', 'scope', 'interaction_scope', 'kind', 'request_id', 'source_sha'):
            with self.subTest(key=key), self.assertRaises(PermissionError):
                self.route(override={key: 'different'})
        for change in ({'pr_repository': 'other/fork'}, {'pr_author_id': 1},
                       {'source_ref': 'refs/heads/main'}, {'source_ref': 'refs/pull/7/head'}):
            with self.subTest(change=change), self.assertRaises(PermissionError):
                self.route(**change)
        del self.data['pr_repository']
        with self.assertRaises(PermissionError):
            self.route()

    def test_fleet_targets_one_unprivileged_mac_after_admission(self):
        text = (Path(__file__).resolve().parents[2] / '.github/workflows/fleet.yml').read_text()
        self.assertEqual(text.count("if: needs.admit.outputs.kind == 'probe' && needs.admit.outputs.rebuild_macos == 'false'"), 3)
        section = text.split('\n  rebuild-macos:\n')[1].split('\n  probe:\n')[0]
        for marker in ('name: Rebuild macOS ${{ needs.admit.outputs.request_id }} @${{ needs.admit.outputs.source_sha }}',
                       'name: Verify signed rebuild source', 'name: Check native ACP Runtime',
                       'name: Check native macOS desktop', 'needs: admit', "if: needs.admit.outputs.kind == 'probe' && needs.admit.outputs.rebuild_macos == 'true'",
                       'runs-on: khor-macos-arm64', 'repository: colehank/khor',
                       'ref: ${{ needs.admit.outputs.source_sha }}', 'persist-credentials: false',
                       'test "$(git rev-parse HEAD)" = "$SOURCE_SHA"', 'test "$(uname -m)" = arm64',
                       'run: bash tests/ci/native-runtime.sh', 'run: bash tests/ci/macos-desktop.sh'):
            self.assertIn(marker, section)
        for forbidden in ('secrets.', 'inputs.', 'permissions:', 'continue-on-error:'):
            self.assertNotIn(forbidden, section)
