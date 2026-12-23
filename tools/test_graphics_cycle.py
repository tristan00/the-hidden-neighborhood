import ast
import asyncio
import io
import json
import tempfile
import unittest
from pathlib import Path
from unittest.mock import Mock, patch

import graphics_cycle as cycle
import jsonschema
from graphics import capture, review


def metrics(fps=80, p95=15):
    return {"live_ultra": {"mean_fps": fps, "p95_ms": p95}}


def card(score):
    return {
        key: {"score": score, "evidence": "street.png", "versus": "target", "improve": "adjust"}
        for key in review.CATEGORIES
    }


def verdict():
    return {"A": card(8), "B": card(7), "preferred": "A", "reason": "better", "regressions": [], "requests": []}


def judge(data, perf=None):
    return review.decide(data, "A", metrics(), metrics(), perf or metrics())


class Tests(unittest.TestCase):
    def test_inert_default(self):
        with (
            patch.object(cycle, "initialize", side_effect=AssertionError),
            patch.object(cycle, "shared", side_effect=AssertionError),
        ):
            self.assertEqual(asyncio.run(cycle.run(cycle.parse([]))), cycle.plan())

    def test_adapter_default(self):
        script = Path(cycle.__file__).with_name("graphics_cycle_workflow.py")
        wrapper = compile(script.read_text(encoding="utf8"), str(script), "exec", ast.PyCF_ALLOW_TOP_LEVEL_AWAIT)
        log = Mock()
        with patch.object(cycle, "run", side_effect=AssertionError):
            asyncio.run(eval(wrapper, {"args": {}, "log": log}))
        log.assert_called_once()

    def test_scenes(self):
        scenes = list(capture.batches())
        self.assertEqual(scenes, list(capture.batches()))
        self.assertEqual(len(scenes), 9)
        keys = [key for _, _, poses, _ in scenes for key in poses]
        self.assertEqual(len(keys), len(set(keys)))
        self.assertEqual(len(keys), 49)
        self.assertEqual(len(scenes[-1][2]), len(scenes[-1][3]))
        for site in capture.SITES:
            self.assertEqual({tier for name, tier, _, _ in scenes if name == site}, set(capture.TIERS))

    def test_trail(self):
        trail = "t,x\n" + "".join(f"{n / 100},0\n" for n in range(3601))
        self.assertAlmostEqual(capture.timings(io.StringIO(trail))["mean_fps"], 100)
        for incomplete in ("", "t\n0\n3\n", "t\n0\nnan\n25\n"):
            with self.assertRaises(ValueError):
                capture.timings(io.StringIO(incomplete))

    def test_invalid_bench(self):
        with self.assertRaises(ValueError):
            capture.bench({"views": [], "frames": 0}, 2)
        with self.assertRaises(ValueError):
            judge(verdict(), metrics(float("nan")))

    def test_reject_incomplete_verdict(self):
        data = verdict()
        del data["A"]["people"]
        with self.assertRaises(jsonschema.ValidationError):
            cycle.validate(data, review.VERDICT)

    def test_blind_order(self):
        result = judge(verdict())
        self.assertTrue(result["passed"])
        self.assertFalse(review.decide(verdict(), "B", metrics(), metrics(), metrics())["accepted"])

    def test_commercial_threshold(self):
        result = review.decide(verdict(), "A", metrics(42), metrics(48), metrics(51))
        self.assertTrue(result["accepted"])
        self.assertFalse(result["passed"])
        self.assertEqual(list(result["next"]), ["speed"])

    def test_regression(self):
        for perf in (metrics(59), metrics(70), metrics(80, 19)):
            self.assertFalse(judge(verdict(), perf)["accepted"])
        data = verdict()
        data["A"]["movement"]["score"] = 6
        self.assertIn("wild", judge(data)["next"])
        data = verdict()
        data["regressions"] = [{"worse": "A", "lane": "props", "evidence": "glass"}]
        self.assertFalse(judge(data)["accepted"])

    def test_capture_contract_with_fake_processes(self):
        with tempfile.TemporaryDirectory() as d:
            root = Path(d)
            folder = root / "test"

            def process(cmd, **options):
                self.assertEqual(options["cwd"], root)
                if "tools/eval_models.py" in cmd:
                    capture.write(cmd[-1], {"summary": {"total_glbs": 212, "failed_glbs": 0}})
                elif "--poses" in cmd:
                    items = capture.read(cmd[cmd.index("--poses") + 1])
                    if "--figures" in cmd:
                        self.assertEqual(len(capture.read(cmd[-1])), len(items))
                    else:
                        row = {"mean_fps": 80, "p95_ms": 16, "frames": 200}
                        capture.write(
                            cmd[-1], dict(row, frames=len(items) * 200, views=[row] * len(items), draws=5, triangles=10)
                        )
                elif "--trail" in cmd:
                    self.assertIn("--headless", cmd)
                    self.assertIn("ultra", cmd)
                    self.assertIn("1920x1080", cmd)
                    cmd[cmd.index("--trail") + 1].write_text("t,x\n" + "".join(f"{n / 100},0\n" for n in range(3601)))
                elif "tools/graphics/record.py" in cmd:
                    capture.write(folder / "recording.json", {"span_s": 120})
                elif cmd[0] == "ffmpeg":
                    for i in range(1, 9):
                        Path(str(cmd[-1]).replace("%02d", str(i))).touch()
                elif cmd[0] != "cargo":
                    self.fail(str(cmd))
                return Mock(returncode=0)

            with (
                patch.object(capture.subprocess, "run", side_effect=process),
                patch.object(capture, "check_image") as check,
            ):
                measured = capture.capture(root, root, folder, "ffmpeg", lambda label: None)
            self.assertEqual(check.call_count, 49)
            self.assertEqual(len(measured), 9)
            self.assertAlmostEqual(measured["live_ultra"]["mean_fps"], 100)

    def test_dirty_files_preserved(self):
        with tempfile.TemporaryDirectory() as d:
            repo = Mock()
            repo.git.side_effect = ["base", ""]
            repo.changed_paths.return_value = ["user_file"]
            controller = cycle.Cycle(Path(d), {"maps": d, "head": "base"}, Mock(), repo, None, False)
            with self.assertRaisesRegex(RuntimeError, "user_file"):
                controller.check()
            self.assertEqual(repo.git.call_count, 2)

    def test_reference_diversity(self):
        item = {"game": "one", "url": "https://example.org", "timestamp": "0:30", "observed": "light"}
        with self.assertRaises(ValueError):
            cycle.validate(
                {"sources": [item, item], "standards": dict.fromkeys(review.CATEGORIES, "goal")}, review.REFERENCES
            )

    def test_board_and_runner_separation(self):
        with tempfile.TemporaryDirectory() as d:
            repo = cycle.shared(Path(d) / "work", Path(d))
            self.assertEqual(repo.ROOT, Path(d) / "work")
            self.assertEqual(repo.CYCLES_ROOT, Path(d))


class Offline:
    def __init__(self, folder):
        self.head = "base"
        self.refs = {}
        self.files = []
        self.calls = []
        self.captures = 0
        self.stop = False
        self.folder = folder

    def git(self, cmd, *args, **kwargs):
        if cmd == "rev-parse":
            if args[0] == "HEAD":
                return self.head
            return self.refs.get(args[-1], "")
        if cmd == "branch":
            if args[0] != "--show-current":
                self.refs["refs/heads/" + args[0]] = args[1]
            return ""
        if cmd == "switch":
            self.head = args[-1]
        elif cmd == "commit":
            self.head += "x"
            self.files = []
        elif cmd != "add":
            raise AssertionError(cmd)
        return ""

    async def run(self, role, task, schema, stem):
        self.calls.append(role)
        options = [line for line in task.splitlines() if line.startswith("Optional tools:")]
        if options != [
            "Optional tools: Blender, FFmpeg, image generation, OpenCV, Python, Sculta, video analysis, web browser."
        ]:
            raise AssertionError((role, options))
        normalized = " ".join(task.split())
        if (
            "Rebuild affected assets from their generators" in normalized
            or "extract sequences from demo.mp4" in normalized
        ):
            raise AssertionError(role)
        if schema is review.REFERENCES:
            return {
                "sources": [
                    {"game": k, "url": "https://example.org", "timestamp": "0:30", "observed": "light"}
                    for k in ("game1", "game2")
                ],
                "standards": dict.fromkeys(review.CATEGORIES, "standard"),
            }
        if schema is review.AUDIT:
            return {"direction": "natural", "scores": card(6), "briefs": dict.fromkeys(review.LANES, "improve")}
        if schema is review.EDIT:
            if role == "wild":
                self.files = ["tools/anatomy.py"]
            return {"changes": "edit", "remaining": "none"}
        if self.stop:
            self.stop = False
            raise TimeoutError("test")
        data = verdict()
        if self.captures == 2:
            data["requests"] = [{"target": "A", "lane": "wild", "change": "improve"}]
        return data

    def capture(self, root, maps, path, ffmpeg, progress):
        self.captures += 1
        (path / "shots").mkdir(parents=True)
        (path / "demo.mp4").write_bytes(b"fixture")
        capture.write(path / "metrics.json", metrics(40 if self.captures == 3 else 80))


class Checkpoints(unittest.TestCase):
    def test_repair_prompt(self):
        with tempfile.TemporaryDirectory() as d:
            folder = Path(d)
            sim = Offline(folder)
            repo = cycle.shared(folder / "work", folder)
            repo.git = sim.git
            repo.changed_paths = lambda: sim.files
            sim.log = sim.phase = lambda msg: None
            state = {
                "id": "test",
                "head": "base",
                "maps": d,
                "round": 1,
                "best": 0,
                "ticket": "",
                "history": [{"commit": "earlier"}],
                "tasks": {"wild": ["improve"]},
                "edited": {"wild": {"files": ["tools/anatomy.py"]}},
            }
            capture.write(folder / "audit.json", {})
            controller = cycle.Cycle(folder, state, sim, repo, None, False)
            with (
                patch.object(controller, "measure", side_effect=[capture.VerificationError("fixture"), TimeoutError]),
                self.assertRaises(TimeoutError),
            ):
                asyncio.run(controller.iteration())
            self.assertEqual(sim.calls, ["wild"])
            self.assertTrue((folder / "round_1" / "repair_wild.json").is_file())

    def test_offline_resume_and_restore(self):
        with (
            tempfile.TemporaryDirectory() as d,
            patch.object(cycle, "board", side_effect=AssertionError),
            patch.object(cycle.secrets, "choice", return_value="A"),
        ):
            folder = Path(d) / "test"
            folder.mkdir()
            sim = Offline(folder)
            sim.stop = True
            repo = cycle.shared(folder / "work", folder)
            repo.git = sim.git
            repo.changed_paths = lambda: sim.files
            sim.log = sim.phase = lambda msg: None
            state = {
                "id": "test",
                "head": "base",
                "base": "base",
                "maps": "none",
                "inputs": {},
                "round": 0,
                "max_rounds": 2,
                "best": 0,
                "edited": {},
                "history": [],
                "ticket": "",
            }
            with patch.object(capture, "inputs", return_value={}), patch.object(capture, "capture", sim.capture):
                with self.assertRaises(TimeoutError):
                    asyncio.run(cycle.Cycle(folder, state, sim, repo, None, False).execute())
                saved = capture.read(folder / "state.json")
                summary = asyncio.run(cycle.Cycle(folder, saved, sim, repo, None, False).execute())
            self.assertEqual(summary["best"], 1)
            self.assertEqual(summary["status"], "needs_review")
            self.assertEqual(sim.head, "basex")
            self.assertEqual(sim.captures, 3)
            self.assertEqual(sim.calls.count("wild"), 2)
            self.assertEqual(sim.calls.count("people"), 1)
            self.assertEqual(set(sim.calls), {"reference study", "art direction", "independent critic", *review.LANES})
            self.assertEqual(sim.refs["refs/heads/graphics-rounds/test-2"], "basexx")
            self.assertEqual(sim.refs["refs/heads/graphics-cycle/test"], "basex")
            self.assertTrue((folder / "comparison.html").exists())
            self.assertEqual(json.loads((folder.parent / "history.jsonl").read_text())["best"], 1)


if __name__ == "__main__":
    unittest.main()
