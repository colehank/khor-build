"""Synthetic Win32 counters only; no process, backend or user profile access."""
import importlib.util
from pathlib import Path
import unittest
from unittest.mock import patch
from types import SimpleNamespace
import json

SPEC = importlib.util.spec_from_file_location("rc44_metrics", Path(__file__).parents[1] / "rc44_read_stability.py")
METRICS = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(METRICS)


class API:
    def parents(self):
        return [(11, 1, False), (22, 11, True), (33, 22, True), (44, 11, True), (55, 11, True), (66, 1, True)]

    def process(self, pid):
        if pid == 44: raise METRICS.ResourceSampleError(0, 5)
        return {"start": 9 if pid == 55 else 10, "cpu_seconds": pid / 11, "rss_bytes": pid * 10}


class Resources(unittest.TestCase):
    def test_observer_only_exports_aggregate_counters_for_owned_live_webview(self):
        class Tree(API):
            def parents(self): return super().parents()[:3]
            def identity(self, pid): return 10
        self.assertEqual(METRICS.observer_counters(11, 1, Tree()), {
            "guiCpuSeconds": 1, "treeCpuSeconds": 6, "rssBytes": 110, "treeRssBytes": 660,
        })
        with self.assertRaises(ValueError):
            METRICS.observer_counters(11, 2, Tree())
        for rows in (API().parents()[:1], API().parents()):
            with patch.object(Tree, "parents", return_value=rows), self.assertRaises(ValueError):
                METRICS.observer_counters(11, 1, Tree())
        with patch.object(Tree, "identity", side_effect=[10, 12]), self.assertRaises(ValueError):
            METRICS.observer_counters(11, 1, Tree())

    def test_owned_tree_and_pid_reuse_do_not_include_other_processes(self):
        result = METRICS.windows_resource_sample(11, API())
        self.assertEqual(result["process_count"], 3)
        self.assertEqual(result["tree_cpu_seconds"], 6)
        self.assertEqual(result["tree_rss_bytes"], 660)
        self.assertEqual(result["tree_errors"], 1)
        self.assertEqual(result["tree_webview_processes"],2)
        self.assertEqual(result["tree_skipped"], 1)
        self.assertNotIn((66, 10), result["_cpu_by_process"])

    def test_retirement_does_not_follow_a_reused_parent_generation(self):
        class Reused:
            def identity(self,pid):return 20
            def parents(self):return [(22,11,True)]
        known={11:10}
        live,errors=METRICS.live_owned_tree(Reused(),known)
        self.assertEqual(live,{})
        self.assertEqual(known,{11:10})
        self.assertEqual(errors,0)

    def test_retirement_captures_late_owned_children_and_skips_an_older_parent(self):
        class Current:
            def identity(self,pid):return {11:10,22:11,33:12,55:9}[pid]
            def parents(self):return [(22,11,True),(33,22,True),(55,11,False)]
        known={11:10}
        live,errors=METRICS.live_owned_tree(Current(),known)
        self.assertEqual(live,{11:10,22:11,33:12})
        self.assertEqual(known,live)
        self.assertEqual(errors,0)


class ResourceRows(unittest.IsolatedAsyncioTestCase):
    async def test_scheduler_emits_numeric_counters_and_drops_pid_creation_keys(self):
        run = object.__new__(METRICS.Run)
        run.args = SimpleNamespace(gui_pid=11)
        run.resource_api = API()
        run.resource_samples = []
        run.resource_previous = None
        run.process_start = None
        run.emit = lambda **row: row
        with patch.object(METRICS.sys, 'platform', 'win32'):
            await run.resources()
            await run.resources()
        row = run.resource_samples[-1]
        self.assertEqual(row['outcome'], 'ok')
        self.assertEqual(row['cpu_percent'], 0)
        self.assertNotIn('start', row)
        self.assertNotIn('_cpu_by_process', row)
        self.assertGreaterEqual(row['sample_duration_ms'], 0)
        json.dumps(row)

    def test_root_error_is_not_replaced_with_a_zero_sample(self):
        class Denied(API):
            def process(self, pid): raise METRICS.ResourceSampleError(0, 5)
        with self.assertRaises(METRICS.ResourceSampleError) as failure:
            METRICS.windows_resource_sample(11, Denied())
        self.assertEqual(METRICS.resource_error_facts(failure.exception),
                         {"resource_error_code": 2, "resource_stage_code": 0, "winerror": 5})

    def test_exiting_child_is_visible_as_skipped_and_not_a_global_failure(self):
        class Exiting(API):
            def process(self, pid):
                if pid == 22: raise METRICS.ResourceSampleError(0, 87)
                return super().process(pid)
        result = METRICS.windows_resource_sample(11, Exiting())
        self.assertEqual(result["tree_skipped"], 2)
        self.assertEqual(result["tree_errors"], 1)


if __name__ == "__main__": unittest.main()
