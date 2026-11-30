import os
import shutil
import subprocess
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).parent))
from common import areas

ROOT = Path(__file__).resolve().parents[2]
WORK = ROOT / "target" / "harness"
EXE = Path(os.environ.get("HARNESS_EXE", ROOT / "target" / "release" / "harness.exe"))


def build():
    src = ROOT / "crates" / "area_describer"
    for sub in ("src", "models"):
        shutil.rmtree(WORK / sub, ignore_errors=True)
        shutil.copytree(src / sub, WORK / sub)
    (WORK / "src" / "main.rs").write_text("fn main() {\n    harness::harness::main();\n}\n")
    shutil.copy(Path(__file__).parent / "harness.rs", WORK / "src" / "harness.rs")
    lib = WORK / "src" / "lib.rs"
    lib.write_text("pub mod harness;\n" + lib.read_text(encoding="utf-8"), encoding="utf-8")
    toml = (src / "Cargo.toml").read_text()
    toml = toml.replace('name = "area_describer"', 'name = "harness"').replace("version.workspace = true", 'version = "0.0.0"')
    toml = toml.replace("edition.workspace = true", 'edition = "2021"').replace("publish.workspace = true", "publish = false")
    toml = toml.replace('path = "../area"', f'path = "{(ROOT / "crates" / "area").as_posix()}"')
    (WORK / "Cargo.toml").write_text(toml + "\n[workspace]\n")
    shutil.copy(ROOT / "Cargo.lock", WORK / "Cargo.lock")
    env = dict(os.environ, CARGO_TARGET_DIR=str(ROOT / "target"))
    subprocess.run(["cargo", "build", "--release", "--quiet"], cwd=WORK, env=env, check=True)


def run(cmd, a, *extra):
    subprocess.run([str(EXE), cmd, str(a.dir), str(a.lat), str(a.lon), str(a.size), *map(str, extra)], check=True)


if __name__ == "__main__":
    build()
