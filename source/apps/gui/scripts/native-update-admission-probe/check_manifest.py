#!/usr/bin/env python3
"""Lightweight manifest/lock regressions. Cargo and native processes are never run."""
import contextlib
import importlib.util
import io
import json
from pathlib import Path
import subprocess
import sys
import tempfile
import tomllib
import unittest
from unittest.mock import patch

sys.dont_write_bytecode = True
spec = importlib.util.spec_from_file_location('native_update_probe', Path(__file__).with_name('run.py'))
probe = importlib.util.module_from_spec(spec)
spec.loader.exec_module(probe)


class ProbeManifestTests(unittest.TestCase):
    def test_actual_generation_inherits_all_candidate_patches_and_reseeds_old_lock(self):
        with tempfile.TemporaryDirectory(prefix='khor-update-manifest-') as scratch:
            out = Path(scratch) / 'evidence'
            original = (probe.REPO / 'Cargo.lock').read_bytes()
            expected = probe.inherited_patches(probe.REPO)
            self.assertIn('iroh', expected['crates-io'])
            builds = []

            def build(command, **kwargs):
                builds.append(command)
                self.assertEqual(command[:2], ['cargo', 'build'])
                self.assertEqual(kwargs['cwd'], probe.REPO)
                self.assertEqual((out / 'rust/Cargo.lock').read_bytes(), original)
                return subprocess.CompletedProcess(command, 0)

            for run in range(2):
                if run:
                    (out / 'rust/Cargo.lock').write_text('previous failed probe resolved the wrong registry graph')
                with patch.object(sys, 'argv', ['run.py', '--out', str(out), '--build-only']), patch.object(sys, 'platform', 'darwin'), patch.object(probe.subprocess, 'run', side_effect=build), patch.object(probe.subprocess, 'check_output', return_value='synthetic-candidate\n'), contextlib.redirect_stdout(io.StringIO()):
                    probe.main()
                manifest = tomllib.loads((out / 'rust/Cargo.toml').read_text())
                self.assertEqual(manifest['patch'], expected)
                self.assertEqual(manifest['workspace']['resolver'], tomllib.loads((probe.REPO / 'Cargo.toml').read_text())['workspace']['resolver'])
                for entries in manifest['patch'].values():
                    for dependency in entries.values():
                        if isinstance(dependency, dict) and 'path' in dependency:
                            self.assertTrue(Path(dependency['path']).is_absolute())
                            self.assertTrue(Path(dependency['path']).is_dir())
                receipt = json.loads((out / 'production-receipt.json').read_text())
                self.assertTrue(receipt['built_only'])
                self.assertEqual(receipt['patches'], expected)
            self.assertEqual(len(builds), 2)
            self.assertEqual((probe.REPO / 'Cargo.lock').read_bytes(), original)

    def test_patch_toml_serializer_preserves_nonpath_fields(self):
        value = {'git': 'https://synthetic.invalid/dependency', 'rev': 'abc', 'features': ['test'], 'default-features': False}
        self.assertEqual(tomllib.loads('dependency=' + probe.toml_value(value))['dependency'], value)

    def test_lock_rejects_registry_substitute_for_vendored_iroh(self):
        package = next(item for item in tomllib.loads((probe.REPO / 'Cargo.lock').read_text())['package'] if item['name'] == 'iroh' and not item.get('source'))
        with tempfile.TemporaryDirectory() as scratch:
            resolved = Path(scratch) / 'Cargo.lock'
            resolved.write_text('[[package]]\nname="iroh"\nversion=' + json.dumps(package['version']) + '\nsource="registry+https://github.com/rust-lang/crates.io-index"\n')
            with self.assertRaisesRegex(RuntimeError, 'outside candidate lock'):
                probe.verify_lock(probe.REPO / 'Cargo.lock', resolved)

    def test_lock_accepts_candidate_subset_plus_probe_but_rejects_version_drift(self):
        package = next(item for item in tomllib.loads((probe.REPO / 'Cargo.lock').read_text())['package'] if item['name'] == 'serde_json')
        with tempfile.TemporaryDirectory() as scratch:
            resolved = Path(scratch) / 'Cargo.lock'
            text = '[[package]]\nname="khor-native-update-admission-probe"\nversion="0.0.0"\n[[package]]\nname="serde_json"\nversion=' + json.dumps(package['version']) + '\nsource=' + json.dumps(package['source']) + '\n'
            resolved.write_text(text)
            probe.verify_lock(probe.REPO / 'Cargo.lock', resolved)
            resolved.write_text(text.replace(json.dumps(package['version']), '"999.0.0"'))
            with self.assertRaisesRegex(RuntimeError, 'outside candidate lock'):
                probe.verify_lock(probe.REPO / 'Cargo.lock', resolved)


if __name__ == '__main__':
    unittest.main()
