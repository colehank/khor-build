import copy
import json
from pathlib import Path
import sys
import tempfile
import unittest

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
import ios_candidate_testflight as ios
from release_manifest import files

SOURCE = "1" * 40
SHARED_JOBS = {
    "agent", "developer-lab", "gui", "ios-native-ui", "ios-terminal-keyboard", "mac-icon",
    "mac-updates", "node-native", "ssh-install-native", "scripts", "windows-agent-process",
    "runtime-store / verify (macos-26)", "runtime-store / verify (ubuntu-24.04)",
    "runtime-store / verify (windows-2025)",
    "session-execution / native-contracts (macos-26)",
    "session-execution / native-contracts (ubuntu-24.04)",
    "session-execution / native-contracts (windows-2025)",
    "history-scroll / verify (chromium)", "history-scroll / verify (webkit)",
    "scroll-lifecycle / verify (chromium)", "scroll-lifecycle / verify (webkit)",
}
TAG = "v0.2.0-rc.30"


def job(name, conclusion="success"):
    return dict(name=name, head_sha=SOURCE, status="completed", conclusion=conclusion)


class IOSCandidateTests(unittest.TestCase):
    def quality(self):
        run = dict(head_sha=SOURCE, head_branch="main", status="completed", conclusion="success",
                   path=".github/workflows/quality.yml")
        jobs = [job(name) for name in sorted(SHARED_JOBS | {"frontend / build", "session-attention-unit"})]
        return run, jobs

    def producer(self):
        run = dict(head_sha=SOURCE, head_branch=TAG, path=".github/workflows/release.yml")
        jobs = [job("quality / " + name) for name in sorted(SHARED_JOBS)]
        jobs += [job("frontend / build"), job("ios")]
        jobs += [job("quality / " + name, "skipped") for name in
                 ("dsh-integration", "frontend", "session-attention-unit")]
        return run, jobs

    def test_requires_every_shared_gate_without_skipping(self):
        run, jobs = self.quality()
        ios.require_quality(run, jobs, SOURCE)
        for field, value in [("conclusion", "skipped"), ("status", "in_progress"), ("head_sha", "2" * 40)]:
            bad = copy.deepcopy(jobs)
            bad[0][field] = value
            with self.subTest(field=field), self.assertRaises(ValueError):
                ios.require_quality(run, bad, SOURCE)
        with self.assertRaises(ValueError):
            ios.require_quality(run, jobs[:-1], SOURCE)

    def test_quality_from_another_source_or_workflow_is_rejected(self):
        run, jobs = self.quality()
        for field, value in [("head_sha", "2" * 40), ("head_branch", "feature"), ("path", "other.yml")]:
            bad = {**run, field: value}
            with self.subTest(field=field), self.assertRaises(ValueError):
                ios.require_quality(bad, jobs, SOURCE)

    def test_signed_ssh_gate_is_required_in_main_and_candidate(self):
        for producer in (False, True):
            run, jobs = self.producer() if producer else self.quality()
            name = ("quality / " if producer else "") + "ssh-install-native"
            def verify(rows):
                if producer:
                    ios.require_ios_producer(run, rows, SOURCE, TAG)
                else:
                    ios.require_quality(run, rows, SOURCE)
            with self.subTest(producer=producer, missing=True), self.assertRaises(ValueError):
                verify([row for row in jobs if row["name"] != name])
            for conclusion in ("failure", "skipped", "cancelled"):
                bad = copy.deepcopy(jobs)
                next(row for row in bad if row["name"] == name)["conclusion"] = conclusion
                with self.subTest(producer=producer, conclusion=conclusion), self.assertRaises(ValueError):
                    verify(bad)

    def test_all_scroll_browsers_are_required_in_main_and_candidate(self):
        for producer in (False, True):
            run, jobs = self.producer() if producer else self.quality()
            def verify(rows):
                if producer:
                    ios.require_ios_producer(run, rows, SOURCE, TAG)
                else:
                    ios.require_quality(run, rows, SOURCE)
            verify(jobs)
            for group, engine in ((group, engine) for group in ("history-scroll", "scroll-lifecycle")
                                  for engine in ("chromium", "webkit")):
                name = ("quality / " if producer else "") + f"{group} / verify ({engine})"
                with self.subTest(producer=producer, group=group, engine=engine, missing=True), self.assertRaises(ValueError):
                    verify([row for row in jobs if row["name"] != name])
                for conclusion in ("failure", "skipped", "cancelled"):
                    bad = copy.deepcopy(jobs)
                    next(row for row in bad if row["name"] == name)["conclusion"] = conclusion
                    with self.subTest(producer=producer, group=group, engine=engine, conclusion=conclusion), self.assertRaises(ValueError):
                        verify(bad)

    def test_original_conditional_dsh_skip_keeps_all_shared_gates_required(self):
        run, jobs = self.quality()
        optional = dict(name="dsh-integration", head_sha=SOURCE,
                        status="completed", conclusion="skipped")
        ios.require_quality(run, jobs + [optional], SOURCE)
        for field, value in [("conclusion", "failure"), ("status", "in_progress"),
                             ("head_sha", "2" * 40), ("conclusion", "success")]:
            bad = {**optional, field: value}
            with self.subTest(field=field, value=value), self.assertRaises(ValueError):
                ios.require_quality(run, jobs + [bad], SOURCE)

    def test_conditional_skip_does_not_admit_unknown_or_duplicate_jobs(self):
        run, jobs = self.quality()
        optional = dict(name="dsh-integration", head_sha=SOURCE,
                        status="completed", conclusion="skipped")
        for extra in [[optional, optional], [{**optional, "name": "unknown"}],
                      [optional, jobs[0]]]:
            with self.subTest(extra=extra), self.assertRaises(ValueError):
                ios.require_quality(run, jobs + extra, SOURCE)

    def test_conditional_skip_cannot_replace_a_missing_or_failed_shared_gate(self):
        run, jobs = self.quality()
        optional = dict(name="dsh-integration", head_sha=SOURCE,
                        status="completed", conclusion="skipped")
        with self.assertRaises(ValueError):
            ios.require_quality(run, jobs[:-1] + [optional], SOURCE)
        for conclusion in ["failure", "skipped", "cancelled"]:
            bad = copy.deepcopy(jobs)
            bad[0]["conclusion"] = conclusion
            with self.subTest(conclusion=conclusion), self.assertRaises(ValueError):
                ios.require_quality(run, bad + [optional], SOURCE)

    def test_ios_must_pass_while_desktop_may_still_be_running(self):
        run, jobs = self.producer()
        jobs.append(dict(name="desktop", status="in_progress", conclusion=None))
        ios.require_ios_producer(run, jobs, SOURCE, TAG)
        next(j for j in jobs if j["name"] == "ios")["conclusion"] = "failure"
        with self.assertRaises(ValueError):
            ios.require_ios_producer(run, jobs, SOURCE, TAG)

    def test_an_old_main_quality_pass_does_not_override_a_failed_producer_gate(self):
        for name in ("mac-updates", "ios-terminal-keyboard", "session-execution / native-contracts (macos-26)"):
            run, jobs = self.producer()
            next(j for j in jobs if j["name"] == "quality / " + name)["conclusion"] = "failure"
            with self.subTest(name=name), self.assertRaises(ValueError):
                ios.require_ios_producer(run, jobs, SOURCE, TAG)

    def test_producer_cannot_ignore_unknown_quality_gates_or_changed_conditional_skips(self):
        run, jobs = self.producer()
        with self.assertRaises(ValueError):
            ios.require_ios_producer(run, jobs + [job("quality / new-check", "failure")], SOURCE, TAG)
        next(j for j in jobs if j["name"] == "quality / session-attention-unit")["conclusion"] = "failure"
        with self.assertRaises(ValueError):
            ios.require_ios_producer(run, jobs, SOURCE, TAG)

    def archive(self, root, **changes):
        (root / "Khor.xcarchive.tar.gz").write_bytes(b"opaque signed archive fixture")
        (root / "build.json").write_text(json.dumps(dict(version="0.2.0", build="1037.1", signed=True, **changes)))
        receipt = dict(schema=1, kind="ios-archive", source_sha=SOURCE, version="0.2.0", run_id="37", files=files(root))
        (root / "receipt.json").write_text(json.dumps(receipt))

    def test_exact_archive_is_accepted_and_modified_payload_rejected(self):
        with tempfile.TemporaryDirectory() as temp:
            root = Path(temp)
            self.archive(root)
            ios.check_archive(root, SOURCE, 37, "0.2.0", "1037.1")
            (root / "Khor.xcarchive.tar.gz").write_bytes(b"replaced")
            with self.assertRaises(ValueError):
                ios.check_archive(root, SOURCE, 37, "0.2.0", "1037.1")

    def test_wrong_producer_source_version_or_build_is_rejected(self):
        with tempfile.TemporaryDirectory() as temp:
            root = Path(temp)
            self.archive(root)
            for source, run, version, build in [("2" * 40, 37, "0.2.0", "1037.1"),
                                                (SOURCE, 38, "0.2.0", "1037.1"),
                                                (SOURCE, 37, "0.3.0", "1037.1"),
                                                (SOURCE, 37, "0.2.0", "1036.1")]:
                with self.subTest(source=source, run=run, version=version, build=build), self.assertRaises(ValueError):
                    ios.check_archive(root, source, run, version, build)

    def test_unsigned_archive_is_rejected_even_with_matching_hashes(self):
        with tempfile.TemporaryDirectory() as temp:
            root = Path(temp)
            self.archive(root)
            (root / "build.json").write_text(json.dumps(dict(version="0.2.0", build="1037.1", signed=False)))
            receipt = json.loads((root / "receipt.json").read_text())
            receipt["files"] = files(root)
            (root / "receipt.json").write_text(json.dumps(receipt))
            with self.assertRaises(ValueError):
                ios.check_archive(root, SOURCE, 37, "0.2.0", "1037.1")


if __name__ == "__main__":
    unittest.main()
