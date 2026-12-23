import os
import shutil
from pathlib import Path
import matplotlib
from PIL import ImageFont

ROOT = Path(__file__).resolve().parents[2]
OUT_DIR = ROOT / "assets" / "fonts"
MPL_TTF = Path(matplotlib.__file__).resolve().parent / "mpl-data" / "fonts" / "ttf"

FONT_SOURCES = {
    "ui_sans.ttf": [
        MPL_TTF / "DejaVuSans.ttf",
        Path(r"C:\Windows\Fonts\segoeui.ttf"),
        Path(r"C:\Windows\Fonts\arial.ttf"),
    ],
    "ui_bold.ttf": [
        MPL_TTF / "DejaVuSans-Bold.ttf",
        Path(r"C:\Windows\Fonts\segoeuib.ttf"),
        Path(r"C:\Windows\Fonts\arialbd.ttf"),
    ],
    "sign_serif.ttf": [
        MPL_TTF / "DejaVuSerif-Bold.ttf",
        MPL_TTF / "DejaVuSerif.ttf",
        Path(r"C:\Windows\Fonts\georgia.ttf"),
    ],
    "mono.ttf": [
        MPL_TTF / "DejaVuSansMono.ttf",
        Path(r"C:\Windows\Fonts\consola.ttf"),
        Path(r"C:\Windows\Fonts\consola.ttf"),
    ],
}


def main():
    OUT_DIR.mkdir(parents=True, exist_ok=True)
    for target_name, candidates in FONT_SOURCES.items():
        chosen = None
        for path in candidates:
            if path.is_file():
                chosen = path
                break
        if chosen is None:
            raise FileNotFoundError(target_name)
        dst = OUT_DIR / target_name
        shutil.copy2(chosen, dst)
        font = ImageFont.truetype(str(dst), 32)
        bbox = font.getbbox("The Hidden Neighborhood 0123456789 N·E·S·W — ×")
        if bbox[2] <= bbox[0] or bbox[3] <= bbox[1]:
            raise RuntimeError(f"invalid glyph bbox for {dst}")
        size = os.path.getsize(dst)
        print(f"OK {target_name} <- {chosen.name} ({size} bytes, bbox={bbox})")


if __name__ == "__main__":
    main()
