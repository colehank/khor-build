"""Owner admission and the limited GitHub App credential contract."""
import io
import json
from pathlib import Path
import sys
import unittest
from unittest import mock

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
import build_bridge as bridge


class BuildBridgeTests(unittest.TestCase):
    def setUp(self):
        self.env = {'GITHUB_REPOSITORY': 'colehank/khor', 'GITHUB_ACTOR_ID': '72941250',
                    'GITHUB_TRIGGERING_ACTOR': 'colehank', 'GITHUB_SHA': 'a'*40}

    def test_owner_push_and_same_repository_pr_select_exact_product_head(self):
        self.assertEqual(bridge.origin(self.env, {}), ('a'*40, None))
        pr = {'user': {'id': 72941250}, 'head': {'sha': 'b'*40, 'repo': {'full_name': 'colehank/khor'}}}
        self.assertEqual(bridge.origin(self.env, {'pull_request': pr})[0], 'b'*40)

    def test_external_actor_rerun_fork_and_pr_author_are_rejected(self):
        for key, value in [('GITHUB_ACTOR_ID', '1'), ('GITHUB_TRIGGERING_ACTOR', 'other'),
                           ('GITHUB_REPOSITORY', 'other/khor')]:
            with self.subTest(key=key), self.assertRaises(PermissionError):
                bridge.origin(dict(self.env, **{key: value}), {})
        for author, repository in [(1, 'colehank/khor'), (72941250, 'other/fork')]:
            pr = {'user': {'id': author}, 'head': {'sha': 'b'*40, 'repo': {'full_name': repository}}}
            with self.subTest(author=author, repository=repository), self.assertRaises(PermissionError):
                bridge.origin(self.env, {'pull_request': pr})

    def test_app_token_requests_only_actions_write_for_the_selected_installation(self):
        response = mock.MagicMock()
        response.__enter__.return_value = io.BytesIO(b'{"token":"fake-test-token"}')
        with mock.patch.object(bridge, 'sign', return_value=b'fake-signature'), mock.patch.object(bridge.urllib.request, 'urlopen', return_value=response) as urlopen, mock.patch('sys.stdout', new_callable=io.StringIO):
            client = bridge.Client('test-private-key', 6279785, 194380557)
            client.refresh()
            request = urlopen.call_args.args[0]
            self.assertEqual(request.full_url, 'https://api.github.com/app/installations/194380557/access_tokens')
            self.assertEqual(json.loads(request.data), {'permissions': {'actions': 'write'}})
            self.assertEqual(request.get_header('Content-type'), 'application/json')
            self.assertEqual(client.token, 'fake-test-token')
            client.refresh()
            self.assertEqual(urlopen.call_count, 1)


if __name__ == '__main__':
    unittest.main()
