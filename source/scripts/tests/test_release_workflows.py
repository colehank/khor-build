"""Guard the release dependency paths that permit independent target progress."""
from pathlib import Path
import re
import os
import subprocess
import textwrap
import unittest

ROOT = Path(__file__).resolve().parents[2] / '.github/workflows'


def jobs(filename):
    source = (ROOT / filename).read_text().split('\njobs:\n', 1)[1]
    matches = list(re.finditer(r'^  ([a-z][a-z0-9_-]*):\n', source, re.MULTILINE))
    return {match.group(1): source[match.end():matches[i+1].start() if i+1 < len(matches) else len(source)]
            for i, match in enumerate(matches)}


def needs(block):
    value = re.search(r'^    needs: (.+)$', block, re.MULTILINE)
    return {name.strip() for name in value.group(1).strip('[]').split(',')} if value else set()


class ReleaseWorkflowTests(unittest.TestCase):
    def test_mac_targets_do_not_wait_for_the_other_runtime_or_package(self):
        release = jobs('release.yml')
        for target in ('arm64', 'x86_64'):
            self.assertEqual(needs(release['mac-' + target]),
                             {'route', 'prepare', 'frontend', 'agent-runtime-macos-' + target})
            self.assertIn('uses: ./.github/workflows/mac-platform.yml', release['mac-' + target])
        mac = jobs('mac-platform.yml')
        self.assertEqual(needs(mac['mac-submit']), {'mac-app'})
        self.assertEqual(needs(mac['mac-notarize']), {'mac-submit'})
        self.assertNotIn('matrix.', (ROOT / 'mac-platform.yml').read_text())
        self.assertIn('if: inputs.notarize', mac['mac-submit'])

    def test_each_runtime_is_built_once_and_consumers_only_wait_for_needed_platforms(self):
        release = jobs('release.yml')
        runtimes = {name for name in release if name.startswith('agent-runtime-')}
        self.assertEqual(len(runtimes), 5)
        for name in runtimes:
            self.assertEqual(needs(release[name]), {'route', 'frontend'})
            self.assertIn('uses: ./.github/workflows/agent-runtime.yml', release[name])
        self.assertNotIn('agent-runtime-windows-x86_64', needs(release['native']))
        self.assertEqual(needs(release['windows-desktop']), {'route', 'frontend', 'agent-runtime-windows-x86_64'})
        self.assertEqual(needs(release['desktop']),
                         {'route', 'frontend', 'agent-runtime-linux-x86_64', 'agent-runtime-linux-aarch64'})

    def test_final_candidate_still_requires_all_product_and_quality_paths(self):
        release = jobs('release.yml')
        self.assertEqual(needs(release['candidate']),
                         {'route', 'quality', 'native', 'ios', 'mac-arm64', 'mac-x86_64', 'desktop', 'windows-desktop'})
        self.assertEqual(needs(release['distribute']), {'route', 'prepare', 'candidate'})
        for name, block in release.items():
            self.assertTrue(needs(block) <= release.keys(), f'{name}: undefined dependency')
        # Keep actual installer checks, provenance validation, saved requests,
        # and post-notarization checks in each independently scheduled chain.
        mac = (ROOT / 'mac-platform.yml').read_text()
        for command in ('check-desktop-installer.py', 'mac_notarization.py package-build',
                        'mac_notarization.py submit', 'mac_notarization.py finish',
                        'notary-intent-', 'notary-request-'):
            self.assertIn(command, mac)
        self.assertIn('check-desktop-installer.py', release['desktop'])
        self.assertIn('reuse_agent_runtime: true', release['windows-desktop'])

    def test_unsigned_preflight_guard_accepts_only_an_unsigned_branch(self):
        prepare = jobs('release.yml')['prepare']
        block = prepare.split('        run: |\n', 1)[1].split('      - id: intent', 1)[0]
        command = textwrap.dedent(block)
        for ref, signed, success in [('refs/heads/candidate', 'false', True),
                                     ('refs/heads/candidate', 'true', False),
                                     ('refs/tags/v0.2.0-rc.43', 'false', False)]:
            with self.subTest(ref=ref, signed=signed):
                result = subprocess.run(['bash', '-e', '-o', 'pipefail', '-c', command],
                                        env={**os.environ, 'GITHUB_REF': ref, 'SIGNED': signed},
                                        text=True, capture_output=True, timeout=5)
                self.assertEqual(result.returncode == 0, success, result.stderr)

    def test_desktop_dispatch_never_submits_a_mac_package_or_builds_a_public_candidate(self):
        release = jobs('release.yml')
        self.assertIn('test "$SIGNED" != true', release['prepare'])
        self.assertIn('refs/heads/*)', release['prepare'])
        self.assertIn('never a release tag', release['prepare'])
        for name in ('quality', 'native', 'ios', 'candidate'):
            self.assertIn("github.event_name != 'workflow_dispatch' || inputs.scope != 'desktop'", release[name])
        for name in ('mac-arm64', 'mac-x86_64'):
            self.assertIn("notarize: ${{ github.event_name != 'workflow_dispatch' || inputs.scope != 'desktop' }}", release[name])


if __name__ == '__main__':
    unittest.main()
