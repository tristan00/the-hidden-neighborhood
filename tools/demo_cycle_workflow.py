import importlib.util
from pathlib import Path

ROOT = Path.cwd()
spec = importlib.util.spec_from_file_location("demo_cycle", ROOT / "tools" / "demo_cycle.py")
demo_cycle = importlib.util.module_from_spec(spec)
spec.loader.exec_module(demo_cycle)


class AntigravityRunner:
    name = "antigravity"
    watch = (
        "directly via `read_file` on the `.mp4`, using the pre-extracted frames, contact sheets and audio "
        "stats (and more ffmpeg extractions if needed) for fine detail"
    )

    def log(self, msg):
        log(msg)

    def phase(self, name):
        phase(name)

    async def run(self, role, prompt, schema, stem):
        if WORKSPACES and ROOT.resolve() != Path(WORKSPACES[0]).resolve():
            prompt = (
                f"WORKTREE ROOT: `{ROOT}`\n"
                f"- You are working inside the git worktree `{ROOT}`, NOT `{WORKSPACES[0]}`.\n"
                f"- Start every shell command with `Set-Location '{ROOT}'; ` and use absolute paths under `{ROOT}` for all file reads, edits, builds and captures.\n"
                f"- Never read or modify files in `{WORKSPACES[0]}` outside `{ROOT}`.\n\n"
                + prompt
            )
        return await agent(prompt=prompt, schema=schema, role=role, type_name="self", workspace="inherit")


await demo_cycle.run_cycle(args, AntigravityRunner())
