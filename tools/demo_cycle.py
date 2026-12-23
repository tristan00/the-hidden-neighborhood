import argparse
import asyncio
import hashlib
import json
import os
import re
import shutil
import subprocess
import time
from datetime import datetime, timezone
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
CYCLES_ROOT = ROOT / "out" / "demo_cycles"
HISTORY_PATH = CYCLES_ROOT / "history.jsonl"
ACTS_ROOT = CYCLES_ROOT / "acts"
DESIGN_DOC = ROOT / "GAME_DESIGN.md"
PILOT_PATH = ROOT / "tools" / "demo_pilot.py"
STORIES_DIR = ROOT / "tools" / "demo_paths"
GAME_PATHS = ("crates/", "defs/", "assets/", "tools/assets/", "tools/blender/", "Cargo.toml", "Cargo.lock")
DEMO_PATHS = ("tools/demo_pilot.py", "tools/demo_pilot/")
ACT_CAP_S = 1200.0
GIT_RULE = "- Do NOT commit, stash, reset, rebase or switch branches; the orchestrator owns git and commits your work when you finish.\n"
BOARD_RULE = "- Use the agent board when applicable.\n"
STORY_RULE = "- The story file is written by the game's author. Never edit it; if the game cannot do something it asks for, report that instead.\n"
PACE_RULE = (
    "- Judge pacing as part of the story: hurried, unnatural movement is a problem, and so are stretches where nothing "
    "happens and the story stalls. Never judge or report the length of the clip itself.\n"
)
DEFAULTS = {
    "path": "",
    "act": 1,
    "video_path": "",
    "top_n": 5,
    "max_kickbacks": 2,
    "email_to": "tristandelforge1@gmail.com",
    "email_account": "",
    "send_email": True,
    "email_max_mb": 16.0,
    "site_dir": "",
    "species": "",
    "notes": "",
    "out_dir": "",
}

STORY_SCHEMA = {
    "type": "object",
    "properties": {
        "summary": {"type": "string"},
        "moments": {
            "type": "array",
            "items": {
                "type": "object",
                "properties": {
                    "moment": {"type": "string"},
                    "shown": {"type": "string", "enum": ["clear", "unclear", "missing"]},
                    "timestamps": {"type": "string"},
                    "evidence": {"type": "string"},
                    "cause": {"type": "string", "enum": ["none", "game", "demo", "both"]},
                },
                "required": ["moment", "shown", "timestamps", "evidence", "cause"],
            },
        },
        "pacing": {"type": "string"},
    },
    "required": ["summary", "moments", "pacing"],
}

STAGE1_SCHEMA = {
    "type": "object",
    "properties": {
        "summary": {"type": "string"},
        "story_delivery": STORY_SCHEMA,
        "player_pull": {
            "type": "object",
            "properties": {
                "explore": {"type": "string"},
                "stealth": {"type": "string"},
                "combat": {"type": "string"},
                "animal_society": {"type": "string"},
            },
            "required": ["explore", "stealth", "combat", "animal_society"],
        },
        "reference_games": {
            "type": "array",
            "items": {
                "type": "object",
                "properties": {
                    "title": {"type": "string"},
                    "genres_and_overlap": {"type": "string"},
                    "relevant_strengths": {"type": "string"},
                },
                "required": ["title", "genres_and_overlap", "relevant_strengths"],
            },
        },
        "game_issues": {
            "type": "array",
            "items": {
                "type": "object",
                "properties": {
                    "id": {"type": "string"},
                    "title": {"type": "string"},
                    "severity": {"type": "string", "enum": ["critical", "major", "moderate"]},
                    "pillar": {
                        "type": "string",
                        "enum": [
                            "feel_and_visuals",
                            "explore",
                            "stealth",
                            "combat",
                            "animal_society",
                            "audio",
                            "ui",
                        ],
                    },
                    "timestamps": {"type": "string"},
                    "evidence": {"type": "string"},
                    "player_impact": {"type": "string"},
                    "design_options": {
                        "type": "array",
                        "items": {
                            "type": "object",
                            "properties": {
                                "philosophy": {"type": "string"},
                                "example_games": {
                                    "type": "array",
                                    "items": {"type": "string"},
                                },
                                "approach": {"type": "string"},
                            },
                            "required": ["philosophy", "example_games", "approach"],
                        },
                    },
                },
                "required": [
                    "id",
                    "title",
                    "severity",
                    "pillar",
                    "timestamps",
                    "evidence",
                    "player_impact",
                    "design_options",
                ],
            },
        },
        "demo_issues": {
            "type": "array",
            "items": {
                "type": "object",
                "properties": {
                    "id": {"type": "string"},
                    "title": {"type": "string"},
                    "severity": {"type": "string", "enum": ["critical", "major", "moderate"]},
                    "timestamps": {"type": "string"},
                    "evidence": {"type": "string"},
                    "why_it_hurts_showcase": {"type": "string"},
                },
                "required": ["id", "title", "severity", "timestamps", "evidence", "why_it_hurts_showcase"],
            },
        },
        "top_recommendations": {
            "type": "array",
            "items": {"type": "string"},
        },
    },
    "required": [
        "summary",
        "story_delivery",
        "player_pull",
        "reference_games",
        "game_issues",
        "demo_issues",
        "top_recommendations",
    ],
}

STAGE2_SCHEMA = {
    "type": "object",
    "properties": {
        "summary": {"type": "string"},
        "planned_items": {
            "type": "array",
            "items": {
                "type": "object",
                "properties": {
                    "id": {"type": "string"},
                    "source_audit_id": {"type": "string"},
                    "title": {"type": "string"},
                    "chosen_philosophy": {"type": "string"},
                    "root_cause": {"type": "string"},
                    "files_and_symbols": {
                        "type": "array",
                        "items": {"type": "string"},
                    },
                    "implementation_steps": {
                        "type": "array",
                        "items": {"type": "string"},
                    },
                    "video_acceptance_criteria": {"type": "string"},
                    "regression_risks": {
                        "type": "array",
                        "items": {"type": "string"},
                    },
                },
                "required": [
                    "id",
                    "source_audit_id",
                    "title",
                    "chosen_philosophy",
                    "root_cause",
                    "files_and_symbols",
                    "implementation_steps",
                    "video_acceptance_criteria",
                    "regression_risks",
                ],
            },
        },
        "deferred_issues": {
            "type": "array",
            "items": {"type": "string"},
        },
        "verification_commands": {
            "type": "array",
            "items": {"type": "string"},
        },
    },
    "required": [
        "summary",
        "planned_items",
        "deferred_issues",
        "verification_commands",
    ],
}

STAGE3_SCHEMA = {
    "type": "object",
    "properties": {
        "summary": {"type": "string"},
        "changes_by_item": {
            "type": "array",
            "items": {
                "type": "object",
                "properties": {
                    "item_id": {"type": "string"},
                    "files_touched": {
                        "type": "array",
                        "items": {"type": "string"},
                    },
                    "what_changed": {"type": "string"},
                    "how_verified": {"type": "string"},
                },
                "required": ["item_id", "files_touched", "what_changed", "how_verified"],
            },
        },
        "showcase_notes": {
            "type": "array",
            "items": {
                "type": "object",
                "properties": {
                    "item_id": {"type": "string"},
                    "where_and_how_to_see_it": {"type": "string"},
                },
                "required": ["item_id", "where_and_how_to_see_it"],
            },
        },
        "tests_run": {
            "type": "array",
            "items": {"type": "string"},
        },
        "known_caveats": {
            "type": "array",
            "items": {"type": "string"},
        },
    },
    "required": ["summary", "changes_by_item", "showcase_notes", "tests_run", "known_caveats"],
}

STAGE4_SCHEMA = {
    "type": "object",
    "properties": {
        "video_path": {"type": "string"},
        "summary": {"type": "string"},
        "beats": {
            "type": "array",
            "items": {
                "type": "object",
                "properties": {
                    "start": {"type": "string"},
                    "end": {"type": "string"},
                    "shows": {"type": "string"},
                    "item_ids": {
                        "type": "array",
                        "items": {"type": "string"},
                    },
                },
                "required": ["start", "end", "shows", "item_ids"],
            },
        },
        "pilot_changes": {"type": "string"},
        "demo_issues_addressed": {
            "type": "array",
            "items": {"type": "string"},
        },
        "capture_avg_fps": {"type": "number"},
        "capture_duration_s": {"type": "number"},
        "start_state": {"type": "string"},
        "end_save_dir": {"type": "string"},
        "blocked_moments": {
            "type": "array",
            "items": {
                "type": "object",
                "properties": {
                    "moment": {"type": "string"},
                    "reason": {"type": "string"},
                },
                "required": ["moment", "reason"],
            },
        },
        "game_requests": {
            "type": "array",
            "items": {"type": "string"},
        },
        "known_caveats": {
            "type": "array",
            "items": {"type": "string"},
        },
    },
    "required": [
        "video_path",
        "summary",
        "beats",
        "pilot_changes",
        "demo_issues_addressed",
        "capture_avg_fps",
        "capture_duration_s",
        "start_state",
        "end_save_dir",
        "blocked_moments",
        "game_requests",
        "known_caveats",
    ],
}

STAGE5_SCHEMA = {
    "type": "object",
    "properties": {
        "passed": {"type": "boolean"},
        "summary": {"type": "string"},
        "cold_watch_notes": {"type": "string"},
        "story_delivery": STORY_SCHEMA,
        "item_verdicts": {
            "type": "array",
            "items": {
                "type": "object",
                "properties": {
                    "item_id": {"type": "string"},
                    "title": {"type": "string"},
                    "status": {"type": "string", "enum": ["fixed", "partial", "unfixed", "not_shown"]},
                    "timestamps": {"type": "string"},
                    "evidence": {"type": "string"},
                },
                "required": ["item_id", "title", "status", "timestamps", "evidence"],
            },
        },
        "regressions": {
            "type": "array",
            "items": {
                "type": "object",
                "properties": {
                    "severity": {"type": "string", "enum": ["critical", "major", "minor"]},
                    "owner": {"type": "string", "enum": ["game", "demo"]},
                    "title": {"type": "string"},
                    "timestamps": {"type": "string"},
                    "evidence": {"type": "string"},
                },
                "required": ["severity", "owner", "title", "timestamps", "evidence"],
            },
        },
        "game_kickback": {"type": "string"},
        "demo_kickback": {"type": "string"},
    },
    "required": [
        "passed",
        "summary",
        "cold_watch_notes",
        "story_delivery",
        "item_verdicts",
        "regressions",
        "game_kickback",
        "demo_kickback",
    ],
}

EMAIL_SCHEMA = {
    "type": "object",
    "properties": {
        "sent": {"type": "boolean"},
        "draft_created": {"type": "boolean"},
        "account": {"type": "string"},
        "recipient": {"type": "string"},
        "attachment_path": {"type": "string"},
        "attachment_mb": {"type": "number"},
        "details": {"type": "string"},
    },
    "required": [
        "sent",
        "draft_created",
        "account",
        "recipient",
        "attachment_path",
        "attachment_mb",
        "details",
    ],
}


def options(raw):
    opts = dict(DEFAULTS)
    opts.update({k: v for k, v in dict(raw or {}).items() if v is not None})
    opts["top_n"] = max(1, int(opts["top_n"]))
    opts["max_kickbacks"] = max(0, int(opts["max_kickbacks"]))
    opts["email_max_mb"] = float(opts["email_max_mb"])
    opts["send_email"] = bool(opts["send_email"])
    for k in ("path", "video_path", "email_to", "email_account", "site_dir", "species", "notes", "out_dir"):
        opts[k] = str(opts[k] or "").strip()
    opts["act"] = max(1, int(opts["act"]))
    opts["email_account"] = opts["email_account"] or opts["email_to"]
    return opts


class ClaudeRunner:
    name = "claude"
    watch = (
        "by viewing the pre-extracted frames and contact sheets as images (you cannot play video directly), "
        "extracting more frames with ffmpeg wherever you need finer timing, and analysing audio through the "
        "spectrogram, loudness stats and ffmpeg audio filters"
    )

    def __init__(self, model="", permission_mode="auto", timeout_h=4.0):
        self.exe = self.find_exe()
        self.model = model
        self.permission_mode = permission_mode
        self.timeout_s = timeout_h * 3600
        self.env = {
            k: v
            for k, v in os.environ.items()
            if not ((k.startswith("CLAUDE") and k != "CLAUDE_CONFIG_DIR") or k == "ANTHROPIC_BASE_URL")
        }

    @staticmethod
    def find_exe():
        found = shutil.which("claude")
        if not found:
            raise RuntimeError("The `claude` CLI is not on PATH.")
        p = Path(found)
        if p.suffix.lower() in (".cmd", ".bat", ".ps1", ""):
            native = p.parent / "node_modules" / "@anthropic-ai" / "claude-code" / "bin" / "claude.exe"
            if native.is_file():
                return str(native)
        return found

    def log(self, msg):
        print(msg, flush=True)

    def phase(self, name):
        print(f"\n=== {name} ===", flush=True)

    def base_cmd(self, schema):
        cmd = [self.exe, "-p", "--output-format", "json", "--permission-mode", self.permission_mode]
        if self.model:
            cmd += ["--model", self.model]
        return cmd + ["--json-schema", json.dumps(schema)]

    def call(self, cmd, prompt, out_path):
        try:
            r = subprocess.run(
                cmd,
                input=prompt,
                capture_output=True,
                text=True,
                encoding="utf-8",
                errors="replace",
                cwd=ROOT,
                env=self.env,
                timeout=self.timeout_s,
            )
        except subprocess.TimeoutExpired:
            return {"is_error": True, "result": f"timed out after {self.timeout_s / 3600:.1f} h"}
        out_path.write_text(r.stdout or "", encoding="utf-8")
        try:
            data = json.loads(r.stdout)
        except ValueError:
            return {"is_error": True, "result": ((r.stdout or "")[-800:] + (r.stderr or "")[-800:]).strip()}
        result = str(data.get("result", ""))
        if "Failed to authenticate" in result:
            raise RuntimeError(f"Claude CLI is not signed in. Run `claude auth login` in a terminal, then retry. ({result})")
        return data

    def preflight(self):
        schema = {"type": "object", "properties": {"ok": {"type": "boolean"}}, "required": ["ok"]}
        cmd = [self.exe, "-p", "--output-format", "json", "--model", "haiku", "--json-schema", json.dumps(schema)]
        probe = CYCLES_ROOT / "preflight_claude.json"
        probe.parent.mkdir(parents=True, exist_ok=True)
        data = self.call(cmd, "Return ok=true.", probe)
        if data.get("is_error") or not isinstance(data.get("structured_output"), dict):
            raise RuntimeError(f"Claude CLI preflight failed: {data.get('result')}")

    async def run(self, role, prompt, schema, stem):
        cmd = self.base_cmd(schema)
        data = await asyncio.to_thread(self.call, cmd, prompt, stem.with_name(stem.name + "_claude.json"))
        result = data.get("structured_output")
        if (data.get("is_error") or not isinstance(result, dict)) and data.get("session_id"):
            repair = (
                "You ended without returning the required structured result. Do not redo the work. "
                "Inspect what you already did and return the structured result now."
            )
            retry_cmd = cmd + ["--resume", str(data["session_id"])]
            data = await asyncio.to_thread(self.call, retry_cmd, repair, stem.with_name(stem.name + "_claude_repair.json"))
            result = data.get("structured_output")
        if data.get("is_error") or not isinstance(result, dict):
            raise RuntimeError(f"{role} returned no structured result: {str(data.get('result'))[:800]}")
        return result


def schema_error(data, schema):
    try:
        import jsonschema
    except ImportError:
        if not isinstance(data, dict):
            return "result is not a JSON object"
        missing = [k for k in schema.get("required", []) if k not in data]
        return f"missing required fields: {missing}" if missing else ""
    try:
        jsonschema.validate(data, schema)
    except jsonschema.ValidationError as e:
        where = "/".join(str(x) for x in e.absolute_path) or "<root>"
        return f"{e.message} (at {where})"
    return ""


class RelayRunner:
    name = "relay"
    watch = ClaudeRunner.watch

    def __init__(self, timeout_h=6.0, poll_s=5.0):
        self.dir = CYCLES_ROOT / "relay" / datetime.now().strftime("%Y%m%d_%H%M%S")
        self.dir.mkdir(parents=True, exist_ok=True)
        (CYCLES_ROOT / "relay" / "current.txt").write_text(str(self.dir), encoding="utf-8")
        self.count = 0
        self.timeout_s = timeout_h * 3600
        self.poll_s = poll_s

    def log(self, msg):
        print(msg, flush=True)

    def phase(self, name):
        print(f"\n=== {name} ===", flush=True)

    async def run(self, role, prompt, schema, stem):
        self.count += 1
        base = self.dir / f"{self.count:02d}_{stem.name}"
        request_path = base.with_name(base.name + ".request.json")
        result_path = base.with_name(base.name + ".result.json")
        task = (
            f"{prompt}\n\n"
            "RESULT DELIVERY:\n"
            f"- When you are completely finished, write your final result as one JSON object that matches the JSON Schema in the `schema` field of `{request_path}`, to `{result_path}`.\n"
            "- Write it to a temporary file in the same directory first, then rename it to that path, so it never appears half-written.\n"
            "- If the file is rejected, a `.error.txt` file appears next to it explaining why; fix the JSON and write it again."
        )
        tmp = request_path.with_name(request_path.name + ".tmp")
        tmp.write_text(json.dumps({"role": role, "result_path": str(result_path), "schema": schema, "task": task}, indent=2), encoding="utf-8")
        tmp.replace(request_path)
        self.log(f"Relay request {request_path.name}: waiting for {result_path.name}")
        deadline = time.monotonic() + self.timeout_s
        rejects = 0
        while True:
            if result_path.is_file():
                try:
                    data = json.loads(result_path.read_text(encoding="utf-8"))
                    err = schema_error(data, schema)
                except ValueError as e:
                    data, err = None, f"not valid JSON: {e}"
                if not err:
                    return data
                rejects += 1
                result_path.replace(base.with_name(f"{base.name}.rejected{rejects}.json"))
                base.with_name(base.name + ".error.txt").write_text(err, encoding="utf-8")
                self.log(f"Relay result for {base.name} rejected: {err}")
            if time.monotonic() > deadline:
                raise RuntimeError(f"{role}: no valid relay result after {self.timeout_s / 3600:.1f} h ({result_path})")
            await asyncio.sleep(self.poll_s)


class Reporter:
    def __init__(self, runner):
        self.runner = runner
        self.path = None

    def attach(self, path):
        self.path = path

    def write(self, line):
        if self.path:
            with open(self.path, "a", encoding="utf-8") as f:
                f.write(line + "\n")

    def say(self, msg):
        stamp = datetime.now().strftime("%H:%M:%S")
        self.write(f"[{stamp}] {msg}")
        self.runner.log(msg)

    def phase(self, name):
        self.write(f"\n=== {name} ===")
        self.runner.phase(name)


def git(*git_args, check=True):
    r = subprocess.run(
        ["git", *git_args],
        cwd=ROOT,
        capture_output=True,
        text=True,
        encoding="utf-8",
        errors="replace",
    )
    if check and r.returncode != 0:
        raise RuntimeError(f"git {' '.join(git_args)} failed: {(r.stderr or r.stdout).strip()}")
    return r.stdout.strip() if r.returncode == 0 else ""


def changed_paths():
    r = subprocess.run(
        ["git", "status", "--porcelain", "-z", "-uall"],
        cwd=ROOT,
        capture_output=True,
        text=True,
        encoding="utf-8",
        errors="replace",
        check=True,
    )
    tokens = r.stdout.split("\0")
    paths = []
    i = 0
    while i < len(tokens):
        entry = tokens[i]
        i += 1
        if len(entry) < 4:
            continue
        paths.append(entry[3:])
        if entry[0] in "RC" and i < len(tokens):
            if entry[0] == "R" and tokens[i]:
                paths.append(tokens[i])
            i += 1
    return paths


def owned(path, prefixes):
    return any(path == p or (p.endswith("/") and path.startswith(p)) for p in prefixes)


def enforce_ownership(prefixes):
    stray = [p for p in changed_paths() if not owned(p, prefixes)]
    for p in stray:
        in_head = subprocess.run(["git", "cat-file", "-e", f"HEAD:{p}"], cwd=ROOT, capture_output=True).returncode == 0
        if in_head:
            git("restore", "--source=HEAD", "--staged", "--worktree", "--", p)
            continue
        git("rm", "-q", "--cached", "--ignore-unmatch", "--", p)
        f = ROOT / p
        if f.is_file():
            f.unlink()
    return stray


def checkpoint(message):
    if changed_paths():
        git("add", "-A")
        git("commit", "-q", "-m", message)
    return git("rev-parse", "--short", "HEAD")


def find_ffmpeg():
    exe = shutil.which("ffmpeg")
    if exe:
        return exe
    try:
        import imageio_ffmpeg
        return imageio_ffmpeg.get_ffmpeg_exe()
    except Exception:
        return None


def find_vcvars64():
    for base in (
        Path(r"C:\Program Files (x86)\Microsoft Visual Studio"),
        Path(r"C:\Program Files\Microsoft Visual Studio"),
    ):
        if not base.is_dir():
            continue
        for p in sorted(base.glob("*/*/VC/Auxiliary/Build/vcvars64.bat"), reverse=True):
            if p.is_file():
                return str(p)
    return None


def find_gmail():
    found = shutil.which("gmail")
    if found:
        return found
    shim = Path.home() / ".gemini" / "antigravity" / "bin" / "gmail.cmd"
    return str(shim) if shim.is_file() else None


def find_pilot_seed():
    if PILOT_PATH.is_file():
        return None
    candidates = [p for p in (ROOT / "out").glob("_*/drive_demo.py") if p.is_file()]
    if not candidates:
        return None
    candidates.sort(key=lambda p: p.stat().st_mtime, reverse=True)
    return candidates[0]


def ffmpeg_run(ffmpeg_exe, ff_args):
    return subprocess.run(
        [ffmpeg_exe, "-hide_banner", "-y", *ff_args],
        cwd=ROOT,
        capture_output=True,
        text=True,
        encoding="utf-8",
        errors="replace",
        timeout=1800,
    )


def prepare_media(video, out_dir, ffmpeg_exe):
    if not ffmpeg_exe:
        return "No pre-extracted media (ffmpeg unavailable)."
    frames = out_dir / "frames"
    sheets = out_dir / "sheets"
    frames.mkdir(parents=True, exist_ok=True)
    sheets.mkdir(parents=True, exist_ok=True)
    ffmpeg_run(ffmpeg_exe, ["-i", str(video), "-vf", "fps=1,scale=640:-2", "-q:v", "4", str(frames / "t_%04d.jpg")])
    ffmpeg_run(ffmpeg_exe, ["-i", str(video), "-vf", "fps=1,scale=320:-2,tile=4x4", "-q:v", "4", str(sheets / "sheet_%03d.jpg")])
    spectrum = out_dir / "audio_spectrum.png"
    stats = out_dir / "audio_stats.txt"
    ffmpeg_run(ffmpeg_exe, ["-i", str(video), "-lavfi", "showspectrumpic=s=1600x512:legend=1", str(spectrum)])
    r = ffmpeg_run(ffmpeg_exe, ["-i", str(video), "-vn", "-af", "volumedetect,ebur128", "-f", "null", "-"])
    lines = [ln for ln in (r.stderr or "").splitlines() if "volumedetect" in ln or "Parsed_ebur128" not in ln]
    stats.write_text("\n".join(lines[-60:]), encoding="utf-8")
    n_frames = len(list(frames.glob("t_*.jpg")))
    parts = [
        f"Pre-extracted media for `{video.name}` in `{out_dir}`:",
        f"- `frames/t_NNNN.jpg`: {n_frames} frames at 1 fps; `t_0001.jpg` is about 0 s, `t_0061.jpg` about 60 s.",
        "- `sheets/sheet_NNN.jpg`: 4x4 contact sheets of those frames; `sheet_001` covers 0–16 s, `sheet_002` 16–32 s, and so on.",
    ]
    if spectrum.is_file():
        parts.append("- `audio_spectrum.png`: spectrogram of the whole soundtrack.")
    parts.append("- `audio_stats.txt`: loudness and peak statistics.")
    return "\n".join(parts)


def sanitize_win_subject(text):
    replacements = [
        ("%", " percent"),
        ('"', "'"),
        ("&", " and "),
        ("|", " - "),
        ("<", "("),
        (">", ")"),
    ]
    out = text
    for old, new in replacements:
        out = out.replace(old, new)
    return " ".join(out.split())


def resolve_source_video(raw_path):
    if raw_path:
        p = Path(raw_path)
        if not p.is_absolute():
            p = ROOT / p
        if not p.is_file() or p.stat().st_size == 0:
            raise FileNotFoundError(f"Configured video_path does not exist or is empty: {p}")
        return p
    out_dir = ROOT / "out"
    candidates = [
        p
        for p in out_dir.glob("*.mp4")
        if p.is_file() and not p.stem.lower().endswith("_hq") and p.stat().st_size > 0
    ]
    if not candidates:
        raise FileNotFoundError(f"No non-HQ .mp4 demo video found in {out_dir}")
    candidates.sort(key=lambda p: p.stat().st_mtime, reverse=True)
    return candidates[0]


def load_story(path_id):
    f = STORIES_DIR / f"{path_id}.md"
    if not f.is_file():
        known = ", ".join(sorted(p.stem for p in STORIES_DIR.glob("*.md"))) or "none"
        raise FileNotFoundError(f"No demo path story {f}; known paths: {known}")
    text = f.read_text(encoding="utf-8")
    parts = re.split(r"^##\s+Act\s+(\d+)\s*[—–-]\s*(.+?)\s*$", text, flags=re.M)
    acts = {}
    for n, title, body in zip(parts[1::3], parts[2::3], parts[3::3], strict=True):
        acts[int(n)] = {"title": title, "text": body.strip()}
    if not acts:
        raise ValueError(f"{f} has no `## Act N — Title` sections")
    return {"id": path_id, "file": f, "intro": parts[0].strip(), "acts": acts}


def act_hash(story, n):
    return hashlib.sha256((story["intro"] + "\n\n" + story["acts"][n]["text"]).encode("utf-8")).hexdigest()[:16]


def act_label(story, n):
    return f"{story['id']} act {n} ({story['acts'][n]['title']})"


def story_block(story, n):
    act = story["acts"][n]
    earlier = ", ".join(f"Act {k} — {story['acts'][k]['title']}" for k in sorted(story["acts"]) if k < n) or "none"
    return (
        f"DEMO PATH STORY: `{story['file']}` (read the whole file for who the animal is and how earlier acts left it)\n"
        f"This run covers Act {n} — {act['title']}. Earlier acts: {earlier}.\n\n"
        f"--- Act {n} — {act['title']} ---\n{act['text']}\n--- end of act ---\n"
    )


def act_dir(path_id, n):
    return ACTS_ROOT / path_id / f"act_{n}"


def act_record(path_id, n):
    f = act_dir(path_id, n) / "latest.json"
    if not f.is_file():
        return None
    rec = json.loads(f.read_text(encoding="utf-8"))
    rec["video"] = Path(rec["video"])
    rec["end_save"] = Path(rec["end_save"]) if rec.get("end_save") else None
    return rec


def store_act(path_id, n, story_hash, run_id, video, end_save, verified, commit):
    d = act_dir(path_id, n)
    d.mkdir(parents=True, exist_ok=True)
    clip = d / f"{run_id}.mp4"
    if Path(video).resolve() != clip.resolve():
        shutil.copy2(video, clip)
    save_dst = None
    if end_save and Path(end_save).is_dir() and any(Path(end_save).iterdir()):
        save_dst = d / f"{run_id}_save"
        if save_dst.exists():
            shutil.rmtree(save_dst)
        shutil.copytree(end_save, save_dst)
    rec = {
        "path": path_id,
        "act": n,
        "story_hash": story_hash,
        "run_id": run_id,
        "video": str(clip),
        "end_save": str(save_dst) if save_dst else "",
        "verified": bool(verified),
        "commit": commit,
        "stored_at": datetime.now(timezone.utc).isoformat(),
    }
    (d / "latest.json").write_text(json.dumps(rec, indent=2), encoding="utf-8")
    return rec


def resolve_end_save(data, fallback):
    raw = str(data.get("end_save_dir", "")).strip()
    for c in ([Path(raw) if Path(raw).is_absolute() else ROOT / raw] if raw else []) + [fallback]:
        if c.is_dir() and any(c.iterdir()):
            return c
    return None


def render_story_md(data):
    lines = ["## Story Delivery", "", data.get("summary", "").strip(), ""]
    for m in data.get("moments", []):
        cause = "" if m.get("cause") in ("none", None) else f" (cause: {m['cause']})"
        lines.append(f"- **[{m['shown'].upper()}] {m['moment']}**{cause} ({m['timestamps']}): {m['evidence']}")
    lines.extend(["", f"**Pacing:** {data.get('pacing', '').strip()}", ""])
    return lines


def compress_for_email(src_mp4, dst_mp4, max_mb, ffmpeg_exe, say):
    limit_bytes = int(max_mb * 1024 * 1024)
    if src_mp4.stat().st_size <= limit_bytes:
        return src_mp4
    if not ffmpeg_exe:
        size_mb = src_mp4.stat().st_size / (1024 * 1024)
        raise RuntimeError(
            f"Video {src_mp4} is {size_mb:.2f} MB (exceeds {max_mb:.1f} MB limit) and ffmpeg is unavailable"
        )
    dst_mp4.parent.mkdir(parents=True, exist_ok=True)
    ladder = ((28, 1280), (31, 1280), (34, 960), (36, 854))
    last_err = ""
    for crf, max_w in ladder:
        cmd = [
            ffmpeg_exe,
            "-y",
            "-i",
            str(src_mp4),
            "-c:v",
            "libx264",
            "-preset",
            "medium",
            "-crf",
            str(crf),
            "-vf",
            f"scale='min({max_w},iw)':-2",
            "-pix_fmt",
            "yuv420p",
            "-c:a",
            "aac",
            "-b:a",
            "96k",
            "-movflags",
            "+faststart",
            str(dst_mp4),
        ]
        r = subprocess.run(cmd, cwd=ROOT, capture_output=True, text=True, timeout=600)
        if r.returncode != 0 or not dst_mp4.is_file() or dst_mp4.stat().st_size == 0:
            last_err = (r.stderr or r.stdout).strip()[-500:]
            continue
        if dst_mp4.stat().st_size <= limit_bytes:
            return dst_mp4
    if not dst_mp4.is_file() or dst_mp4.stat().st_size == 0:
        raise RuntimeError(f"ffmpeg compression failed for {src_mp4}: {last_err}")
    final_mb = dst_mp4.stat().st_size / (1024 * 1024)
    say(f"WARNING: compressed video {dst_mp4} is {final_mb:.2f} MB (still above {max_mb:.1f} MB target)")
    return dst_mp4


def append_history(entry):
    HISTORY_PATH.parent.mkdir(parents=True, exist_ok=True)
    with open(HISTORY_PATH, "a", encoding="utf-8") as f:
        f.write(json.dumps(entry) + "\n")


def render_stage1_md(run_id, head, source_video, data):
    pull = data.get("player_pull", {})
    lines = [
        "# Stage 1: Blind Demo Video Audit",
        "",
        f"- **Run ID:** `{run_id}`",
        f"- **Git HEAD:** `{head}`",
        f"- **Source Video:** `{source_video}`",
        "",
        "## Summary",
        "",
        data.get("summary", "").strip(),
        "",
        *render_story_md(data.get("story_delivery", {})),
        "## Player-Pull Assessment",
        "",
        f"- **Explore:** {pull.get('explore', '').strip()}",
        f"- **Stealth:** {pull.get('stealth', '').strip()}",
        f"- **Combat:** {pull.get('combat', '').strip()}",
        f"- **Animal Society:** {pull.get('animal_society', '').strip()}",
        "",
        "## Top Recommendations",
        "",
    ]
    for idx, rec in enumerate(data.get("top_recommendations", []), 1):
        lines.append(f"{idx}. {rec}")
    lines.extend(["", "## Game Issues (Priority)", ""])
    for issue in data.get("game_issues", []):
        lines.extend([
            f"### {issue['id']} [{issue['severity'].upper()}] ({issue['pillar']}) {issue['title']}",
            f"- **Timestamps:** {issue['timestamps']}",
            f"- **Evidence:** {issue['evidence']}",
            f"- **Player Impact:** {issue['player_impact']}",
            "- **Comparative Design Options:**",
        ])
        for opt in issue.get("design_options", []):
            games = ", ".join(opt.get("example_games", []))
            lines.append(f"  - **{opt['philosophy']}** ({games}): {opt['approach']}")
        lines.append("")
    lines.extend(["## Demo Issues", ""])
    for issue in data.get("demo_issues", []):
        lines.extend([
            f"### {issue['id']} [{issue['severity'].upper()}] {issue['title']}",
            f"- **Timestamps:** {issue['timestamps']}",
            f"- **Evidence:** {issue['evidence']}",
            f"- **Why It Hurts Showcase:** {issue['why_it_hurts_showcase']}",
            "",
        ])
    lines.extend(["## Reference Games", ""])
    for g in data.get("reference_games", []):
        lines.append(f"- **{g['title']}** ({g['genres_and_overlap']}): {g['relevant_strengths']}")
    lines.append("")
    return "\n".join(lines).rstrip() + "\n"


def render_stage2_md(run_id, head, top_n, data):
    lines = [
        "# Stage 2: Game Fix Plan",
        "",
        f"- **Run ID:** `{run_id}`",
        f"- **Git HEAD:** `{head}`",
        f"- **Issue Cap:** {top_n}",
        "",
        "## Summary",
        "",
        data.get("summary", "").strip(),
        "",
        "## Planned Items",
        "",
    ]
    for item in data.get("planned_items", []):
        lines.extend([
            f"### {item['id']} {item['title']}",
            f"- **Source Audit ID:** `{item['source_audit_id']}`",
            f"- **Chosen Philosophy:** {item['chosen_philosophy']}",
            f"- **Root Cause:** {item['root_cause']}",
            "- **Files & Symbols:**",
        ])
        for fs in item.get("files_and_symbols", []):
            lines.append(f"  - `{fs}`")
        lines.append("- **Implementation Steps:**")
        for idx, step in enumerate(item.get("implementation_steps", []), 1):
            lines.append(f"  {idx}. {step}")
        lines.append(f"- **Video Acceptance Criteria:** {item['video_acceptance_criteria']}")
        lines.append("- **Regression Risks:**")
        for rr in item.get("regression_risks", []):
            lines.append(f"  - {rr}")
        lines.append("")
    lines.extend(["## Deferred Issues", ""])
    for d in data.get("deferred_issues", []):
        lines.append(f"- {d}")
    lines.extend(["", "## Verification Commands", ""])
    for cmd in data.get("verification_commands", []):
        lines.append(f"- `{cmd}`")
    lines.append("")
    return "\n".join(lines).rstrip() + "\n"


def render_stage5_md(run_id, rnd, video_path, data, effective_passed):
    verdict = "PASS" if effective_passed else "FAIL (KICKBACK)"
    lines = [
        f"# Stage 5: Verification Report (Round {rnd})",
        "",
        f"- **Run ID:** `{run_id}`",
        f"- **Verdict:** **{verdict}**",
        f"- **Model Passed Flag:** `{data.get('passed', False)}`",
        f"- **Verified Video:** `{video_path}`",
        "",
        "## Summary",
        "",
        data.get("summary", "").strip(),
        "",
        "## Cold Watch Notes",
        "",
        data.get("cold_watch_notes", "").strip(),
        "",
        *render_story_md(data.get("story_delivery", {})),
        "## Item Verdicts",
        "",
    ]
    for v in data.get("item_verdicts", []):
        lines.append(f"- **{v['item_id']} [{v['status'].upper()}] {v['title']}** ({v['timestamps']}): {v['evidence']}")
    lines.extend(["", "## Regressions", ""])
    regs = data.get("regressions", [])
    if regs:
        for r in regs:
            lines.append(
                f"- **[{r['severity'].upper()}] [{r['owner'].upper()}] {r['title']}** ({r['timestamps']}): {r['evidence']}"
            )
    else:
        lines.append("- None observed.")
    lines.extend([
        "",
        "## Game Kickback",
        "",
        data.get("game_kickback", "").strip() or "None.",
        "",
        "## Demo Kickback",
        "",
        data.get("demo_kickback", "").strip() or "None.",
        "",
    ])
    return "\n".join(lines).rstrip() + "\n"


def render_email_body_md(run_id, label, status, head, branch, source_video, final_video, rnd, plan_data, verify_data):
    lines = [
        f"## {label}: {status} ({run_id})",
        "",
        f"- **Base HEAD:** `{head}`",
        f"- **Branch:** `{branch}`",
        f"- **Rounds:** {rnd}",
        f"- **Baseline Video:** `{source_video}`",
        f"- **Final Video:** `{final_video}`",
        "",
        "## Plan Summary",
        "",
        plan_data.get("summary", "").strip(),
        "",
        "## Planned Fixes",
        "",
    ]
    for v in verify_data.get("item_verdicts", []):
        lines.append(f"- **{v['item_id']} {v['title']}** ({v['status']}, {v['timestamps']}): {v['evidence']}")
    lines.extend([
        "",
        "## Verification Summary",
        "",
        verify_data.get("summary", "").strip(),
        "",
    ])
    story = verify_data.get("story_delivery") or {}
    if story.get("moments"):
        lines.extend(["## Story Moments", ""])
        for m in story["moments"]:
            lines.append(f"- **[{str(m.get('shown', '')).upper()}] {m.get('moment', '')}** ({m.get('timestamps', '')})")
        lines.append("")
    regs = verify_data.get("regressions", [])
    if regs:
        lines.extend(["## Regressions", ""])
        for r in regs:
            lines.append(f"- **[{str(r.get('severity', '')).upper()}] {r['title']}** ({r['timestamps']}): {r['evidence']}")
        lines.append("")
    for key, title in (("game_kickback", "Open Game Work"), ("demo_kickback", "Open Demo Work")):
        text = str(verify_data.get(key, "")).strip()
        if text and status != "PASSED":
            lines.extend([f"## {title}", "", text, ""])
    lines.extend(["## Cold Watch Notes", "", verify_data.get("cold_watch_notes", "").strip(), ""])
    return "\n".join(lines).rstrip() + "\n"


def check_pass(verify_data, planned_ids):
    verdicts = verify_data.get("item_verdicts", [])
    by_id = {v.get("item_id"): v.get("status") for v in verdicts}
    all_planned_fixed = bool(planned_ids) and all(by_id.get(pid) == "fixed" for pid in planned_ids)
    all_listed_fixed = all(v.get("status") == "fixed" for v in verdicts)
    no_severe_regressions = not any(
        r.get("severity") in ("critical", "major") for r in verify_data.get("regressions", [])
    )
    return bool(verify_data.get("passed")) and all_planned_fixed and all_listed_fixed and no_severe_regressions


def score_round(verify_data, planned_ids):
    by_id = {v.get("item_id"): v.get("status") for v in verify_data.get("item_verdicts", [])}
    regs = verify_data.get("regressions", [])
    severe = [r for r in regs if r.get("severity") in ("critical", "major")]
    unfixed = [pid for pid in planned_ids if by_id.get(pid) != "fixed"]
    game_fail = any(by_id.get(pid) in ("partial", "unfixed") for pid in planned_ids) or any(
        r.get("owner") == "game" for r in severe
    )
    demo_fail = any(by_id.get(pid) in ("not_shown", None) for pid in planned_ids) or any(
        r.get("owner") == "demo" for r in severe
    )
    return {
        "failures": len(unfixed) + len(severe),
        "critical": sum(1 for r in regs if r.get("severity") == "critical"),
        "game_fail": game_fail,
        "demo_fail": demo_fail,
    }


def parse_video(data, fallback_path):
    raw = str(data.get("video_path", "")).strip()
    candidates = []
    if raw:
        p = Path(raw)
        candidates.append(p if p.is_absolute() else (ROOT / p))
    candidates.append(fallback_path)
    for c in candidates:
        if c.is_file() and c.stat().st_size > 0:
            return c
    return None


async def ask(runner, rep, role, prompt, schema, stem):
    stem.parent.mkdir(parents=True, exist_ok=True)
    stem.with_name(stem.name + "_prompt.md").write_text(prompt, encoding="utf-8")
    rep.say(f"Starting {role} ({runner.name} agent)")
    data = await runner.run(role, prompt, schema, stem)
    stem.with_name(stem.name + ".json").write_text(json.dumps(data, indent=2), encoding="utf-8")
    return data


def send_email(rep, opts, run_id, subject, video, body_path, ffmpeg_exe, run_root):
    gmail = find_gmail()
    if not gmail:
        rep.say("Email skipped: no `gmail` CLI found.")
        return {"sent": False, "draft_created": False, "details": "gmail CLI not found"}
    attach = compress_for_email(video, run_root / "final_demo_email.mp4", opts["email_max_mb"], ffmpeg_exe, rep.say)
    subject = sanitize_win_subject(subject)
    env = dict(os.environ, AGY_ACCOUNT=opts["email_account"])
    common = ["--to", opts["email_to"], "--subject", subject, "--md", "--body-file", str(body_path), "--file", str(attach)]
    result = {"sent": False, "draft_created": False, "attachment": str(attach), "details": ""}
    for verb, key in (("send-with-attachment", "sent"), ("create-draft", "draft_created")):
        r = subprocess.run(
            [gmail, "mutate", verb, *common],
            cwd=ROOT,
            capture_output=True,
            text=True,
            encoding="utf-8",
            errors="replace",
            env=env,
            timeout=600,
        )
        result["details"] += f"{verb}: rc={r.returncode} {(r.stdout or '')[-300:]} {(r.stderr or '')[-300:]}\n"
        if r.returncode == 0:
            result[key] = True
            break
    rep.say(f"Email: sent={result['sent']} draft_created={result['draft_created']}")
    return result


def capture_stuck(data):
    try:
        return float(data.get("capture_duration_s") or 0.0) >= ACT_CAP_S * 0.98
    except (TypeError, ValueError):
        return False


def demo_prompt(kind, ctx, rnd=0, max_rounds=0, kickback_block=""):
    act_n = ctx["act"]
    if kind == "baseline":
        header = f"Stage 0: Baseline Capture of Act {act_n} ({ctx['run_id']})"
        refs = "No game changes have been made in this run. You record how the act plays on the current build, so the audit that follows has a clip of this act to watch.\n"
        goal = (
            f"1. Plan how to play Act {act_n} so each moment of the story happens through the player's own actions and reads clearly on screen, "
            "at the pace a real player would play it, with room to pause, look around and react.\n"
            "2. Build the release binary if needed, extend the pilot so it can play this act, and record only this act into the target output video path, "
            "saving the final game state with the pilot's `--save-end` option into the end save directory.\n"
            f"3. Watch your own video {ctx['watch']}. Re-record when the animal plays recklessly, the capture is choppy, or the pilot fails in a way you can fix.\n"
            "4. When the game itself will not let a moment of the story happen (missing behaviour, broken systems), do not fake it and do not drop the rest of the act: "
            "play on as far as the game allows and list each such moment in `blocked_moments` with the reason. These tell the audit what the game cannot do yet.\n"
            "5. Describe every beat only from what frames you extracted from the final video show, at the timestamps you give.\n"
            "6. Return the video path, beats, pilot changes, capture fps and duration, how the act was started (`start_state`), the end save directory, "
            "blocked moments, `game_requests` and honest caveats. Leave `demo_issues_addressed` empty."
        )
    else:
        header = f"Stage 4: Build and Record Act {act_n} — Round {rnd}/{max_rounds} ({ctx['run_id']})"
        refs = (
            f"Stage 1 audit (see its Story Delivery and Demo Issues): `{ctx['stage1_md']}`\n"
            f"Stage 2 game fix plan (items this act must show): `{ctx['stage2_md']}`\n"
            f"Latest game fix report (see `showcase_notes`): `{ctx['latest_stage3']}`\n"
        )
        goal = (
            f"1. Plan how to play Act {act_n} so each moment of the story happens through the player's own actions and reads clearly on screen, "
            "at the pace a real player would play it, with room to pause, look around and react. Address the Stage 1 demo issues, and let every Stage 2 "
            "planned item be seen through the story's own moments, using the `showcase_notes`.\n"
            "2. Build the release binary if needed, improve the pilot, and record only this act into the target output video path, "
            "saving the final game state with the pilot's `--save-end` option into the end save directory.\n"
            f"3. Watch your own video {ctx['watch']}. Re-record if the animal plays recklessly, the capture is choppy, a story moment is unclear, or a planned item is missing.\n"
            "4. Describe every beat only from what frames you extracted from the final video show, at the timestamps you give. If a moment is not clearly in frame, retake it or say so in `known_caveats`.\n"
            "5. Return the video path, beats, pilot changes, addressed demo issue ids, capture fps and duration, how the act was started (`start_state`), "
            "the end save directory, `blocked_moments` (story moments the game would not let you play, with the reason), `game_requests` and honest caveats."
        )
    return (
        f"{header}\n\n"
        f"{ctx['story_text']}\n"
        f"Target vision: `{DESIGN_DOC}`\n"
        f"{refs}"
        f"Demo pilot: `{PILOT_PATH}`\n"
        f"Pilot seed if the pilot does not exist yet: {ctx['seed_text']}\n"
        f"Previous clip of this act: {ctx['prev_clip_text']}\n"
        f"Target output video path: `{ctx['target_video']}`\n"
        f"End save directory: `{ctx['end_save']}`\n"
        f"Scratch/capture directory: `{ctx['work']}`\n"
        f"ffmpeg binary: {ctx['ffmpeg_text']}\n"
        f"vcvars64.bat: {ctx['vcvars_text']}\n"
        f"Overrides:\n{ctx['overrides_text']}\n\n"
        f"HOW THE ACT STARTS:\n{ctx['start_text']}"
        f"{kickback_block}\n\n"
        "HARD RULES (ZERO EXCEPTIONS):\n"
        f"- You own ONLY these paths: {ctx['demo_scope']}. Any change outside them is reverted automatically and invalidates your video. Keep scratch files in the scratch directory above.\n"
        f"{GIT_RULE}"
        f"{BOARD_RULE}"
        f"{STORY_RULE}"
        "- You must NOT change game code, defs or assets. If the game itself blocks the story or a good recording (broken behaviour, capture/IPC bugs), list it in `game_requests` instead of working around it.\n"
        "- The demo pilot is a durable tool reused across cycles and acts: improve it rather than writing throwaway drivers. `AGENTS.md`: zero comments or docstrings in it.\n"
        "- The pilot must work on any build of the map. NEVER put map coordinates, absolute bearings, hand-drawn waypoint paths, or den, thing, animal or kingdom ids and names into it. "
        "Every place is found at run time from `map.json`, `game.json` and the live state through `tools/demo_pilot/scout.py` and `tools/demo_pilot/sites.py`; "
        "`tools/demo_pilot/routes.py` holds tuning only (distances, timings, relative angles, kinds of thing). The game's own navigator supplies the path between places.\n"
        "- When a beat fails, fix the skill or the resolver so it would also work elsewhere, or adjust a tuning value; do not survey the map by hand. "
        "Check what an act will target without launching the game with `python tools/demo_pilot.py plan --path <path> --act <n>`. "
        "`out/demo_pilot/memory/<map>.json` carries which candidates worked or failed between takes on the same map build, and resets itself when the map changes.\n"
        "- Play like a cautious, skilled animal as `GAME_DESIGN.md` describes: use cover, shadow and timing, avoid humans and dogs the way a real animal would, and never sprint the shortest path through danger. Fight when cornered, not by default.\n"
        "- Everything that happens must come from the player's own actions and the game's normal systems: no staged events, teleports or scripted helpers.\n"
        "- Avoiding danger is allowed; steering or framing away from buggy areas to hide defects is NOT.\n"
        "- Record through the pilot, which captures in windowed real-GPU mode (`--windowed`), NEVER `--headless`. The IPC protocol lives in `crates/render/src/script.rs`. Require smooth capture of at least 12 fps average.\n\n"
        f"REQUIRED STEPS:\n{goal}"
    )


async def run_cycle(raw_opts, runner):
    opts = options(raw_opts)
    if not opts["path"]:
        known = ", ".join(sorted(p.stem for p in STORIES_DIR.glob("*.md"))) or "none"
        raise ValueError(f"Choose a demo path with --path (known: {known}) and an act with --act")
    story = load_story(opts["path"])
    act_n = opts["act"]
    if act_n not in story["acts"]:
        raise ValueError(f"{story['file']} has no Act {act_n}; its acts are {sorted(story['acts'])}")
    label = act_label(story, act_n)
    story_hash = act_hash(story, act_n)
    rep = Reporter(runner)
    t0 = time.monotonic()
    override_video = resolve_source_video(opts["video_path"]) if opts["video_path"] else None
    dirty = changed_paths()
    if dirty:
        raise RuntimeError(
            "Working tree is not clean; commit or stash these before starting a demo cycle: " + ", ".join(dirty[:20])
        )
    if hasattr(runner, "preflight"):
        runner.preflight()

    stamp = datetime.now(timezone.utc).strftime("%Y%m%d_%H%M%S")
    head = git("rev-parse", "--short", "HEAD")
    run_id = f"{story['id']}_act{act_n}_{stamp}_{head}"
    branch = f"demo-cycle/{run_id}"
    git("switch", "-q", "-c", branch)
    run_root = Path(opts["out_dir"]) if opts["out_dir"] else (CYCLES_ROOT / run_id)
    run_root.mkdir(parents=True, exist_ok=True)
    rep.attach(run_root / "run.log")
    ffmpeg_exe = find_ffmpeg()
    vcvars64 = find_vcvars64()
    pilot_seed = find_pilot_seed()
    override_lines = []
    if opts["site_dir"]:
        override_lines.append(f"- Site directory override: `{opts['site_dir']}`")
    if opts["species"]:
        override_lines.append(f"- Species override: `{opts['species']}`")
    if opts["notes"]:
        override_lines.append(f"- Extra notes: {opts['notes']}")
    overrides_text = "\n".join(override_lines) if override_lines else "- None."
    ffmpeg_text = f"`{ffmpeg_exe}`" if ffmpeg_exe else "(unavailable on PATH and imageio_ffmpeg not installed)"
    vcvars_text = f"`{vcvars64}`" if vcvars64 else "(not found; rely on PATH)"
    watch = runner.watch
    story_text = story_block(story, act_n)
    game_scope = ", ".join(f"`{p}`" for p in GAME_PATHS)
    demo_scope = ", ".join(f"`{p}`" for p in DEMO_PATHS)

    prev_act = act_record(story["id"], act_n - 1) if act_n > 1 else None
    start_save = prev_act["end_save"] if prev_act and prev_act.get("end_save") and prev_act["end_save"].is_dir() else None
    if act_n == 1:
        start_text = "- Act 1 starts from a fresh game: launch the pilot without `--load-save`.\n"
    elif start_save:
        start_text = (
            f"- Act {act_n} starts where Act {act_n - 1} ended. That act's end save is `{start_save}` (recorded on commit `{prev_act['commit']}`); launch the pilot with `--load-save {start_save}`.\n"
            f"- A save replays the earlier play on the current build, so after loading check that the game state matches how the story leaves Act {act_n - 1}. "
            f"If it does not, play the earlier acts again through the pilot with `--save-end` into your scratch directory (their clip is not used), then record Act {act_n} from that save.\n"
        )
    else:
        start_text = (
            f"- No save exists for the end of Act {act_n - 1}. Play the earlier acts through the pilot with `--save-end` into your scratch directory (their clip is not used), "
            f"then record Act {act_n} from that save with `--load-save`.\n"
        )

    record = act_record(story["id"], act_n)
    ctx = {
        "run_id": run_id,
        "act": act_n,
        "story_text": story_text,
        "watch": watch,
        "seed_text": f"`{pilot_seed}` (copy it into `tools/demo_pilot.py` and improve it)" if pilot_seed and not PILOT_PATH.is_file() else "None.",
        "ffmpeg_text": ffmpeg_text,
        "vcvars_text": vcvars_text,
        "overrides_text": overrides_text,
        "start_text": start_text,
        "demo_scope": demo_scope,
        "prev_clip_text": f"`{record['video']}`" if record and record["video"].is_file() else "None.",
    }
    rep.say(f"Run {run_id}: {label} with {runner.name} agents on branch `{branch}` from `{head}`")

    baseline = None
    baseline_source = ""
    blocked_moments = []
    baseline_commit = head
    if override_video:
        baseline, baseline_source = override_video, "override"
    elif record and record.get("story_hash") == story_hash and record["video"].is_file():
        baseline, baseline_source = record["video"], f"registry ({record['run_id']})"
    else:
        reason = "the act has never been recorded" if not record else "the act's story changed since its last recording"
        rep.phase(f"Demo Cycle {run_id}: Stage 0 Baseline Capture")
        rep.say(f"Stage 0 needed: {reason}")
        base_dir = run_root / "stage0"
        base_dir.mkdir(parents=True, exist_ok=True)
        (base_dir / "demo_work").mkdir(exist_ok=True)
        ctx.update({
            "target_video": base_dir / "baseline.mp4",
            "end_save": base_dir / "end_save",
            "work": base_dir / "demo_work",
        })
        base_data = await ask(runner, rep, "Stage 0: Baseline Capture", demo_prompt("baseline", ctx), STAGE4_SCHEMA, base_dir / "stage0_baseline")
        stray = enforce_ownership(DEMO_PATHS)
        if stray:
            rep.say(f"Stage 0: reverted {len(stray)} out-of-scope change(s): {stray}")
        baseline_commit = checkpoint(f"demo cycle {run_id} stage 0: baseline pilot")
        blocked_moments = list(base_data.get("blocked_moments", []))
        baseline = None if stray else parse_video(base_data, base_dir / "baseline.mp4")
        if baseline is not None and capture_stuck(base_data):
            blocked_moments.append({"moment": "(capture)", "reason": "The baseline capture ran until the orchestrator's safety stop; the pilot got stuck somewhere in the act."})
        if baseline is not None:
            store_act(story["id"], act_n, story_hash, run_id, baseline, resolve_end_save(base_data, base_dir / "end_save"), False, baseline_commit)
            baseline_source = "stage 0"
        rep.say(f"Stage 0 complete: video={baseline} blocked_moments={len(blocked_moments)}")
    ctx["prev_clip_text"] = f"`{baseline}`" if baseline else "None."

    rep.phase(f"Demo Cycle {run_id}: Stage 1 Blind Audit")
    stage1_dir = run_root / "stage1"
    if baseline is not None:
        media_note = prepare_media(baseline, stage1_dir / "media", ffmpeg_exe)
        target_line = f"Target video (Act {act_n} only): `{baseline}`\n"
        watch_task = f"1. Watch the target video {watch}."
    else:
        stage1_dir.mkdir(parents=True, exist_ok=True)
        media_note = "No clip of this act exists: the baseline capture could not record it."
        target_line = "Target video: none.\n"
        watch_task = "1. No clip exists. Audit from the story and the blocked moments below: every moment the game cannot play yet is a game issue."
    blocked_text = ""
    if blocked_moments:
        blocked_text = "\nMoments the baseline player reported the game would not let it play:\n" + "\n".join(
            f"- {b['moment']}: {b['reason']}" for b in blocked_moments
        ) + "\nTreat these as claims to check against the video, not as facts.\n"
    stage1_prompt = (
        f"Stage 1: Blind Demo Video Audit & Comparative Game Design Research ({run_id})\n\n"
        f"{story_text}\n"
        f"{target_line}"
        f"Target vision: `{DESIGN_DOC}`\n"
        f"Inspection scratch directory (for any extracted frames or audio clips): `{stage1_dir}`\n"
        f"ffmpeg binary: {ffmpeg_text}\n\n"
        f"{media_note}\n"
        f"{blocked_text}\n"
        "HARD BLINDNESS & READ-ONLY RULES (ZERO EXCEPTIONS):\n"
        f"- The ONLY repository files you may read are `GAME_DESIGN.md`, which defines what the game should be, and the story file `{story['file'].relative_to(ROOT).as_posix()}`, which defines what this act should show. Use them as your rubric.\n"
        "- You are STRICTLY FORBIDDEN from reading any past audits, reports, `AUDIT.md`, `ARCHITECTURE.md`, `out/audits/`, `out/demo_cycles/` (other than your own inspection directory and the target video above), `git log`, any other demo videos or run directories, or any other repository files (`crates/`, `defs/`, `tools/`).\n"
        "- Do NOT modify any repository files. You may only write temporary extracted frames/audio clips inside the inspection scratch directory above.\n"
        f"{GIT_RULE}\n"
        "EVALUATION CRITERIA:\n"
        "- Story: the act should tell its part of the story on screen, through the player's own actions, so a viewer who never read the story would follow it.\n"
        "- Target vision: grounded, naturalistic feel and gameplay with engaging stealth and combat elements and a rich, cohesive hidden animal kingdom society, as described in `GAME_DESIGN.md`.\n"
        "- Player-pull test: the demo should make the player want to explore, sneak around and be stealthy, engage in combat, and engage with and integrate into an interesting animal society.\n"
        f"{PACE_RULE}\n"
        "TASKS:\n"
        f"{watch_task}\n"
        "2. Fill `story_delivery`: list every moment the act's story asks for and judge whether a viewer sees it `clear`, `unclear` or `missing`, with timestamps and evidence. "
        "Give each its `cause`: `game` when the game itself cannot do it or does it badly, `demo` when the game could but the recording did not play or frame it well, `both`, or `none` when it is clear. Judge `pacing` too.\n"
        "3. Produce separate lists for `game_issues` (priority) and `demo_issues` (issues with how the act was played, routed, framed and recorded). Every story moment caused by the game must also appear as a game issue, and every one caused by the demo as a demo issue. Give concrete timestamps and observable evidence for every issue.\n"
        "4. Gather roughly 20 overlapping games (RPGs with stealth, combat, strategy, and animal elements) in `reference_games`.\n"
        "5. For EVERY item in `game_issues`, provide concrete `design_options` describing the general design philosophies those overlapping games used to address that weakness, naming the example games.\n"
        "6. Fill `player_pull`, `summary`, and `top_recommendations` honestly without softening defects."
    )
    stage1_data = await ask(runner, rep, "Stage 1: Blind Video Audit", stage1_prompt, STAGE1_SCHEMA, stage1_dir / "stage1_audit")
    stage1_json_path = stage1_dir / "stage1_audit.json"
    stage1_md_path = run_root / "stage1_audit.md"
    stage1_md_path.write_text(render_stage1_md(run_id, head, baseline or "(none)", stage1_data), encoding="utf-8")
    rep.say(f"Stage 1 complete: {len(stage1_data.get('game_issues', []))} game issues, {len(stage1_data.get('demo_issues', []))} demo issues, {len(stage1_data.get('reference_games', []))} reference games -> {stage1_md_path}")

    rep.phase(f"Demo Cycle {run_id}: Stage 2 Game Fix Plan")
    stage2_dir = run_root / "stage2"
    stage2_prompt = (
        f"Stage 2: Focused Game Fix Plan ({run_id})\n\n"
        f"Demo path and act under audit: {label}; story file `{story['file']}`\n"
        f"Stage 1 audit report (Markdown): `{stage1_md_path}`\n"
        f"Stage 1 audit data (JSON): `{stage1_json_path}`\n"
        f"Issue cap (`top_n`): {opts['top_n']}\n"
        f"Overrides:\n{overrides_text}\n\n"
        "HARD READ-ONLY & REPO RULES:\n"
        "- You are strictly READ-ONLY: do NOT edit any repository files.\n"
        f"{GIT_RULE}"
        f"{BOARD_RULE}"
        "- Read `stage1_audit.md`, `stage1_audit.json`, `GAME_DESIGN.md`, `ARCHITECTURE.md`, and inspect the relevant codebase files under `crates/`, `defs/`, and `tools/`.\n"
        "- Honor `AGENTS.md`: zero comments, docstrings, or extra documentation files in code changes (only `AUDIT.md`, `ARCHITECTURE.md`, `GAME_DESIGN.md` and the demo path stories may contain prose).\n"
        "- Honor `single-path-priority`: unify or delete superseded paths; NO demo-only hacks, fake props, or parallel fallback paths.\n\n"
        "SCOPE:\n"
        "- You plan GAME fixes only. Stage 1 `demo_issues` (how the demo is played, routed, framed and recorded) are handled by a separate demo stage after the game fixes land; do not plan them.\n\n"
        "PLANNING REQUIREMENTS:\n"
        f"1. Select at most {opts['top_n']} highest-leverage issues from Stage 1 `game_issues`.\n"
        "2. For each planned item, pick the best comparative design philosophy from Stage 1 consistent with `GAME_DESIGN.md` and the codebase architecture, diagnose the real root cause, list exact files and symbols, write concrete implementation steps, define concrete observable `video_acceptance_criteria` that a fresh auditor can pass/fail solely from watching a gameplay video, and note regression risks.\n"
        "3. List remaining Stage 1 game issues under `deferred_issues`.\n"
        "4. Provide exact `verification_commands` (builds/tests) for the fix stage."
    )
    stage2_data = await ask(runner, rep, "Stage 2: Game Fix Planner", stage2_prompt, STAGE2_SCHEMA, stage2_dir / "stage2_plan")
    stage2_md_path = run_root / "stage2_plan.md"
    stage2_md_path.write_text(render_stage2_md(run_id, head, opts["top_n"], stage2_data), encoding="utf-8")
    planned_ids = {item["id"] for item in stage2_data.get("planned_items", [])}
    rep.say(f"Stage 2 complete: {len(planned_ids)} planned item(s) -> {stage2_md_path}")

    max_rounds = opts["max_kickbacks"] + 1
    final_passed = False
    final_video = None
    final_end_save = None
    final_round = 0
    final_verify_data = None
    final_verify_md_path = None
    stop_reason = "max_kickbacks"
    run_game = True
    game_kickback = ""
    demo_kickback = ""
    pending_game_requests = []
    latest_stage3_path = None
    rounds = []
    baseline_text = f"`{baseline}` (its extracted media is in `{stage1_dir / 'media'}`)" if baseline else "none (the act could not be recorded before this run)"

    for rnd in range(1, max_rounds + 1):
        final_round = rnd
        round_dir = run_root / f"round_{rnd}"
        round_dir.mkdir(parents=True, exist_ok=True)
        entry = {"round": rnd, "ran_game_stage": run_game}

        if run_game:
            rep.phase(f"Demo Cycle {run_id}: Stage 3 Game Fix (Round {rnd}/{max_rounds})")
            game_work = round_dir / "game_work"
            game_work.mkdir(parents=True, exist_ok=True)
            kickback_block = ""
            if rnd > 1:
                requests_text = "\n".join(f"  - {r}" for r in pending_game_requests) or "  - None."
                kickback_block = (
                    "\n\nKICKBACK FROM PREVIOUS VERIFICATION:\n"
                    f"- Previous verification report: `{final_verify_md_path}`\n"
                    f"- Previous fix report: `{latest_stage3_path}`\n"
                    f"- Game fixes still required:\n{game_kickback}\n"
                    f"- Game blockers reported by the demo stage:\n{requests_text}\n"
                    f"- Earlier rounds are committed on branch `{branch}`; run `git diff {head}` to see everything changed so far. Do NOT undo valid earlier fixes."
                )
            stage3_prompt = (
                f"Stage 3: Implement Game Fixes — Round {rnd}/{max_rounds} ({run_id})\n\n"
                f"Demo path and act: {label}; story file `{story['file']}`\n"
                f"Stage 2 plan: `{stage2_md_path}`\n"
                f"Stage 1 audit (for reference): `{stage1_md_path}`\n"
                f"Scratch directory for builds, logs and proof clips: `{game_work}`\n"
                f"ffmpeg binary: {ffmpeg_text}\n"
                f"vcvars64.bat: {vcvars_text}\n"
                f"Overrides:\n{overrides_text}"
                f"{kickback_block}\n\n"
                "HARD REPO RULES (ZERO EXCEPTIONS):\n"
                "- `AGENTS.md`: ZERO comments, docstrings, or extra documentation files in code (only `AUDIT.md`, `ARCHITECTURE.md`, `GAME_DESIGN.md` and the demo path stories may contain prose).\n"
                "- `single-path-priority`: Delete/unify superseded paths rather than adding parallel fallbacks or demo-only hacks.\n"
                f"- You own ONLY these paths: {game_scope}. Any change outside them is reverted automatically when you finish. Keep scratch files in the scratch directory above.\n"
                f"{GIT_RULE}"
                f"{BOARD_RULE}"
                f"{STORY_RULE}"
                "- You do NOT record the act and must not touch the demo pilot; a separate demo stage records it after you finish.\n\n"
                "REQUIRED STEPS:\n"
                "1. Implement every planned item in `stage2_plan.md` cleanly at the root cause, judged against `GAME_DESIGN.md`.\n"
                "2. Build the release binaries (`cargo build --release`) and run the `verification_commands` from `stage2_plan.md`. Leave the release build passing.\n"
                f"3. Prove each fix yourself with tests and short targeted clips recorded in windowed real-GPU mode (`--windowed`, never `--headless`) into the scratch directory. Targeted clips may use `--preset`, `--when` or deliberate edge cases. Inspect them {watch}, and iterate until each item meets its `video_acceptance_criteria`.\n"
                "4. In `showcase_notes`, tell the demo stage where, when and how each fix can be seen while playing this act of the story (location, time of day, trigger).\n"
                "5. Return the summary, changes per item, tests run, showcase notes and honest caveats."
            )
            stage3_data = await ask(runner, rep, f"Stage 3: Game Fix (#{rnd})", stage3_prompt, STAGE3_SCHEMA, round_dir / "stage3_game_fix")
            latest_stage3_path = round_dir / "stage3_game_fix.json"
            stray = enforce_ownership(GAME_PATHS)
            if stray:
                rep.say(f"Round {rnd}: reverted {len(stray)} out-of-scope game-stage change(s): {stray}")
            entry["stage3_reverted"] = stray
            entry["stage3_caveats"] = stage3_data.get("known_caveats", [])
            entry["game_commit"] = checkpoint(f"demo cycle {run_id} round {rnd}: game fixes")
            pending_game_requests = []

        rep.phase(f"Demo Cycle {run_id}: Stage 4 Demo (Round {rnd}/{max_rounds})")
        demo_work = round_dir / "demo_work"
        demo_work.mkdir(parents=True, exist_ok=True)
        target_video = round_dir / "demo.mp4"
        end_save_dir = round_dir / "end_save"
        demo_kickback_block = ""
        if demo_kickback:
            report_line = f"- Previous verification report: `{final_verify_md_path}`\n" if final_verify_md_path else ""
            demo_kickback_block = (
                "\n\nKICKBACK FROM PREVIOUS ROUND:\n"
                f"{report_line}"
                f"- Demo fixes required:\n{demo_kickback}\n"
            )
        ctx.update({
            "stage1_md": stage1_md_path,
            "stage2_md": stage2_md_path,
            "latest_stage3": latest_stage3_path,
            "target_video": target_video,
            "end_save": end_save_dir,
            "work": demo_work,
        })
        demo_data = await ask(
            runner, rep, f"Stage 4: Demo (#{rnd})", demo_prompt("demo", ctx, rnd, max_rounds, demo_kickback_block), STAGE4_SCHEMA, round_dir / "stage4_demo"
        )
        stray_demo = enforce_ownership(DEMO_PATHS)
        entry["stage4_reverted"] = stray_demo
        entry["demo_commit"] = checkpoint(f"demo cycle {run_id} round {rnd}: demo pilot")
        new_requests = list(demo_data.get("game_requests", [])) + [
            f"Story moment the game would not let the demo play: {b['moment']} ({b['reason']})" for b in demo_data.get("blocked_moments", [])
        ]
        pending_game_requests += new_requests
        if new_requests:
            rep.say(f"Round {rnd}: demo stage reported {len(new_requests)} game blocker(s): {new_requests}")
        new_video = parse_video(demo_data, target_video)
        stuck = new_video is not None and capture_stuck(demo_data)

        if stray_demo or new_video is None or stuck:
            reasons = []
            if stray_demo:
                reasons.append(f"Out-of-scope changes were reverted ({', '.join(stray_demo)}); the video depended on them. Re-record using only {demo_scope}, and report game blockers in `game_requests`.")
            if new_video is None:
                reasons.append(f"No non-empty video was found at `{demo_data.get('video_path')}` or `{target_video}`. Record a valid playable `.mp4` there.")
            if stuck:
                reasons.append("The capture ran until the orchestrator's safety stop, so the pilot got stuck somewhere in the act. Find where it stalls and fix it.")
            rep.say(f"Round {rnd}: demo stage output invalid; skipping verification. {' '.join(reasons)}")
            entry["result"] = "invalid_demo"
            rounds.append(entry)
            run_game = False
            demo_kickback = "\n".join(reasons)
            continue

        rep.phase(f"Demo Cycle {run_id}: Stage 5 Verify (Round {rnd}/{max_rounds})")
        verify_dir = round_dir / "verify"
        verify_media = prepare_media(new_video, verify_dir / "media", ffmpeg_exe)
        stage5_prompt = (
            f"Stage 5: Independent Demo Verification — Round {rnd}/{max_rounds} ({run_id})\n\n"
            f"{story_text}\n"
            f"Target vision: `{DESIGN_DOC}`\n"
            f"Old Stage 1 audit: `{stage1_md_path}`\n"
            f"Stage 2 plan & acceptance criteria: `{stage2_md_path}`\n"
            f"Newest clip of this act to verify: `{new_video}`\n"
            f"Clip of this act before this run (for comparison): {baseline_text}\n"
            f"Inspection scratch directory: `{verify_dir}`\n"
            f"ffmpeg binary: {ffmpeg_text}\n\n"
            f"{verify_media}\n\n"
            "HARD READ-ONLY & INDEPENDENCE RULES:\n"
            "- You are strictly READ-ONLY: do NOT edit any repository files.\n"
            f"{GIT_RULE}"
            f"- Do NOT trust implementation claims or read game fix or demo stage reports. Judge strictly by watching the newest clip {watch}.\n"
            f"{PACE_RULE}\n"
            "THREE-PASS VERIFICATION PROTOCOL:\n"
            "1. **Cold Watch Pass:** Watch the newest clip cold against `GAME_DESIGN.md` and record any glaring glitches, broken camera/geometry, audio loops, frozen/stuck beats, HUD collisions, choppy low-fps/slow-mo capture (< 10 fps), broken grounded stealth/naturalism (e.g. recklessly sprinting straight into human alleys/crowds without stealth or danger), or regressions in `cold_watch_notes` and `regressions` (classify severity as `critical`, `major`, or `minor`).\n"
            "2. **Story Pass:** Fill `story_delivery`: for every moment this act's story asks for, judge whether a viewer sees it `clear`, `unclear` or `missing`, with timestamps, evidence and `cause` (`game`, `demo`, `both`, or `none` when clear), and judge `pacing`. A moment that was clear in the earlier clip and is now worse is a regression.\n"
            "3. **Plan Grading Pass:** Read `stage1_audit.md` and `stage2_plan.md`, then grade EVERY planned item (`id`) in `item_verdicts` as `fixed`, `partial`, or `unfixed`, citing concrete timestamps and observable evidence from the newest clip. Use `not_shown` when the clip never gives a fair look at the item.\n\n"
            "OWNERSHIP OF FAILURES:\n"
            "- Tag every regression `owner = game` when the game itself is wrong (rendering, physics, AI, audio, UI, balance, danger) or `owner = demo` when the problem is how the act is played, routed, framed or recorded.\n"
            "- `partial`/`unfixed` items are game failures; `not_shown` items are demo failures.\n"
            "- Put game fixes needed in `game_kickback` and demo fixes needed in `demo_kickback`, each clear and actionable. Leave a field empty when nothing is needed there.\n\n"
            "PASS BAR:\n"
            "- Set `passed = true` ONLY IF EVERY planned item is `fixed` AND there are ZERO `critical` or `major` regressions.\n"
            "- Do NOT kick back for unrelated pre-existing minor issues that were deferred in Stage 2."
        )
        verify_data = await ask(runner, rep, f"Stage 5: Verify (#{rnd})", stage5_prompt, STAGE5_SCHEMA, verify_dir / "stage5_verify")
        effective_passed = check_pass(verify_data, planned_ids)
        score = score_round(verify_data, planned_ids)
        verify_md_path = round_dir / "stage5_verify.md"
        verify_md_path.write_text(render_stage5_md(run_id, rnd, new_video, verify_data, effective_passed), encoding="utf-8")
        final_verify_data = verify_data
        final_verify_md_path = verify_md_path
        round_save = resolve_end_save(demo_data, end_save_dir)
        final_video = new_video
        final_end_save = round_save
        entry.update({
            "video": str(new_video),
            "end_save": str(round_save) if round_save else "",
            "verify_md": str(verify_md_path),
            "model_passed": bool(verify_data.get("passed")),
            "effective_passed": effective_passed,
            "score": score,
            "story": [[m.get("moment"), m.get("shown")] for m in verify_data.get("story_delivery", {}).get("moments", [])],
            "commit": git("rev-parse", "--short", "HEAD"),
        })
        rounds.append(entry)

        if effective_passed:
            final_passed = True
            stop_reason = "passed"
            rep.say(f"Round {rnd} PASSED -> {new_video}")
            break

        rep.say(f"Round {rnd} FAILED: failures={score['failures']} critical={score['critical']} game_fail={score['game_fail']} demo_fail={score['demo_fail']} -> {verify_md_path}")
        run_game = score["game_fail"] or not score["demo_fail"]
        game_kickback = (verify_data.get("game_kickback", "").strip() or verify_data.get("summary", "")) if run_game else ""
        demo_kickback = verify_data.get("demo_kickback", "").strip()
        if run_game:
            demo_kickback = (demo_kickback + "\n" if demo_kickback else "") + "The game stage is changing the game again this round; re-record the act on the new build."

    act_entry = None
    if final_video is not None:
        act_entry = store_act(story["id"], act_n, story_hash, run_id, final_video, final_end_save, final_passed, git("rev-parse", "--short", "HEAD"))
        rep.say(f"Stored {label} clip as the act's latest: {act_entry['video']}")

    status_label = {
        "passed": "PASSED",
        "max_kickbacks": "FAILED_AFTER_MAX_KICKBACKS",
    }[stop_reason]

    email_result = None
    if opts["send_email"] and opts["email_to"] and final_video is not None:
        rep.phase(f"Demo Cycle {run_id}: Email Final Demo")
        email_body_path = run_root / "email_body.md"
        email_body_path.write_text(
            render_email_body_md(run_id, label, status_label, head, branch, baseline or "(none)", final_video, final_round, stage2_data, final_verify_data or {}),
            encoding="utf-8",
        )
        subject = f"Hidden Kingdom {label}: {status_label} - {run_id}"
        email_result = send_email(rep, opts, run_id, subject, final_video, email_body_path, ffmpeg_exe, run_root)
    history_entry = {
        "run_id": run_id,
        "path": story["id"],
        "act": act_n,
        "act_title": story["acts"][act_n]["title"],
        "story_hash": story_hash,
        "agents": runner.name,
        "head": head,
        "branch": branch,
        "branch_head": git("rev-parse", "--short", "HEAD"),
        "elapsed_s": round(time.monotonic() - t0, 1),
        "status": status_label,
        "baseline_video": str(baseline) if baseline else None,
        "baseline_source": baseline_source,
        "baseline_blocked_moments": blocked_moments,
        "final_video": str(final_video) if final_video else None,
        "act_record": act_entry,
        "rounds": final_round,
        "max_kickbacks": opts["max_kickbacks"],
        "top_n": opts["top_n"],
        "stage1_md": str(stage1_md_path),
        "stage2_md": str(stage2_md_path),
        "final_verify_md": str(final_verify_md_path) if final_verify_md_path else None,
        "rounds_detail": rounds,
        "email": email_result,
    }
    append_history(history_entry)
    (run_root / "summary.json").write_text(json.dumps(history_entry, indent=2, default=str), encoding="utf-8")

    rep.say(f"Status: {status_label}")
    rep.say(f"Act: {label}")
    rep.say(f"Branch: {branch} (at {history_entry['branch_head']}, base {head})")
    rep.say(f"Baseline: {baseline} ({baseline_source})")
    rep.say(f"Stage 1 Audit: {stage1_md_path}")
    rep.say(f"Stage 2 Plan: {stage2_md_path}")
    rep.say(f"Final Verification: {final_verify_md_path}")
    rep.say(f"Final Video: {final_video}")
    rep.say(f"Email: {email_result}")
    return history_entry


def parse_cli():
    p = argparse.ArgumentParser(description="Hidden Kingdom demo cycle for one act of a demo path story")
    p.add_argument("--path", required=True)
    p.add_argument("--act", type=int, default=DEFAULTS["act"])
    p.add_argument("--video", dest="video_path", default="")
    p.add_argument("--top-n", type=int, default=DEFAULTS["top_n"])
    p.add_argument("--max-kickbacks", type=int, default=DEFAULTS["max_kickbacks"])
    p.add_argument("--email-to", default=DEFAULTS["email_to"])
    p.add_argument("--email-account", default="")
    p.add_argument("--no-email", dest="send_email", action="store_false")
    p.add_argument("--email-max-mb", type=float, default=DEFAULTS["email_max_mb"])
    p.add_argument("--site-dir", default="")
    p.add_argument("--species", default="")
    p.add_argument("--notes", default="")
    p.add_argument("--out-dir", default="")
    p.add_argument("--model", default="")
    p.add_argument("--permission-mode", default="auto")
    p.add_argument("--agent-timeout-h", type=float, default=6.0)
    p.add_argument("--agents", choices=["claude", "relay"], default="claude")
    return vars(p.parse_args())


if __name__ == "__main__":
    cli = parse_cli()
    mode = cli.pop("agents")
    model = cli.pop("model")
    permission_mode = cli.pop("permission_mode")
    timeout_h = cli.pop("agent_timeout_h")
    if mode == "relay":
        runner = RelayRunner(timeout_h=timeout_h)
    else:
        runner = ClaudeRunner(model=model, permission_mode=permission_mode, timeout_h=timeout_h)
    asyncio.run(run_cycle(cli, runner))
