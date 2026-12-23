import sys
from pathlib import Path

tools = Path.cwd() / "tools"
sys.path.insert(0, str(tools))
import graphics_cycle


class AntigravityRunner:
    name = "antigravity"

    def log(self, msg):
        log(msg)

    def phase(self, name):
        phase(name)

    async def run(self, role, prompt, schema, stem):
        return await agent(prompt=prompt, schema=schema, role=role, type_name="self", workspace="inherit")


if args.get("run") is True:
    flags = ["--run"]
    for key in ("maps", "references", "ticket", "resume", "rounds"):
        if args.get(key):
            flags.extend(["--" + key, str(args[key])])
    if args.get("no_board") is True:
        flags.append("--no-board")
    options = graphics_cycle.parse(flags)
    options.agents = "antigravity"
    await graphics_cycle.run(options, AntigravityRunner())
else:
    log(str(graphics_cycle.plan()))
