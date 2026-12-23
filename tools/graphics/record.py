import sys
import time
from pathlib import Path


def record(map_path, folder, ffmpeg):
    sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
    from demo_pilot import media
    from demo_pilot.session import Session
    from demo_pilot.showcase import Showcase
    from demo_pilot.world import World

    from graphics.capture import ROUTE, SECONDS, write

    media.FFMPEG = ffmpeg
    session = Session(
        folder / "pilot",
        map_path,
        species="eurasian_badger",
        when="2026-09-20 19:15:00+01:00",
        budget=600,
        extra=("--quality", "high"),
    )
    try:
        session.wait_ready()
        time.sleep(1)
        beats = Showcase(session, World(map_path), deadline_s=SECONDS + 15).run(route=ROUTE)
        write(folder / "beats.json", beats)
    finally:
        session.quit()
    if session.proc.returncode or not beats:
        raise RuntimeError("Gameplay pilot failed")
    start = beats[0]["start"]
    stats = media.encode(
        session.frames,
        session.audio,
        folder / "demo.mp4",
        start_clock=start,
        end_clock=start + SECONDS + 1 if start is not None else None,
    )
    write(folder / "recording.json", stats)


if __name__ == "__main__":
    record(Path(sys.argv[1]), Path(sys.argv[2]), sys.argv[3])
