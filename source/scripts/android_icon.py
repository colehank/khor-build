"""Generate the Android launcher resources from the shared Khor app icon.

The 1024 px master is the single installed-icon artwork (see
apps/gui/src-tauri/icons/src/README.md). Android needs legacy mipmaps plus
an adaptive foreground/background pair; the foreground keeps the whole
master in the 66% safe zone and the sampled corner colour fills the rest.
Re-run after the master changes:

    python3 scripts/android_icon.py
"""
from pathlib import Path

from PIL import Image, ImageDraw


ROOT = Path(__file__).resolve().parents[1]
MASTER = ROOT / "apps/gui/src-tauri/icons/Icon.icon/Assets/app-icon.png"
RES = ROOT / "apps/gui/src-tauri/gen/android/app/src/main/res"
DENSITIES = {"mdpi": 48, "hdpi": 72, "xhdpi": 96, "xxhdpi": 144, "xxxhdpi": 192}
ADAPTIVE = {"mdpi": 108, "hdpi": 162, "xhdpi": 216, "xxhdpi": 324, "xxxhdpi": 432}


def circle_mask(size: int) -> Image.Image:
    scale = 4
    mask = Image.new("L", (size * scale, size * scale), 0)
    ImageDraw.Draw(mask).ellipse((0, 0, size * scale - 1, size * scale - 1), fill=255)
    return mask.resize((size, size), Image.Resampling.LANCZOS)


def main() -> None:
    with Image.open(MASTER) as source:
        master = source.convert("RGB")
    if master.size != (1024, 1024):
        raise SystemExit(f"app-icon master must be 1024x1024, got {master.size}")

    corners = [
        master.getpixel((0, 0)),
        master.getpixel((1023, 0)),
        master.getpixel((0, 1023)),
        master.getpixel((1023, 1023)),
    ]
    background = "#{:02X}{:02X}{:02X}".format(
        *(sum(corner[channel] for corner in corners) // 4 for channel in range(3))
    )

    for density, size in DENSITIES.items():
        folder = RES / f"mipmap-{density}"
        folder.mkdir(parents=True, exist_ok=True)

        master.resize((size, size), Image.Resampling.LANCZOS).save(
            folder / "ic_launcher.png", optimize=True
        )
        round_icon = master.resize((size, size), Image.Resampling.LANCZOS).convert("RGBA")
        round_icon.putalpha(circle_mask(size))
        round_icon.save(folder / "ic_launcher_round.png", optimize=True)

        foreground_size = ADAPTIVE[density]
        glyph_size = round(foreground_size * 2 / 3)
        glyph = master.resize((glyph_size, glyph_size), Image.Resampling.LANCZOS).convert("RGBA")
        foreground = Image.new("RGBA", (foreground_size, foreground_size), (0, 0, 0, 0))
        foreground.alpha_composite(
            glyph,
            ((foreground_size - glyph_size) // 2, (foreground_size - glyph_size) // 2),
        )
        foreground.save(folder / "ic_launcher_foreground.png", optimize=True)

    values = RES / "values"
    values.mkdir(parents=True, exist_ok=True)
    (values / "ic_launcher_background.xml").write_text(
        '<?xml version="1.0" encoding="utf-8"?>\n'
        "<resources>\n"
        f'    <color name="ic_launcher_background">{background}</color>\n'
        "</resources>\n",
        encoding="utf-8",
    )
    anydpi = RES / "mipmap-anydpi-v26"
    anydpi.mkdir(parents=True, exist_ok=True)
    adaptive = (
        '<?xml version="1.0" encoding="utf-8"?>\n'
        '<adaptive-icon xmlns:android="http://schemas.android.com/apk/res/android">\n'
        '    <foreground android:drawable="@mipmap/ic_launcher_foreground" />\n'
        '    <background android:drawable="@color/ic_launcher_background" />\n'
        "</adaptive-icon>\n"
    )
    (anydpi / "ic_launcher.xml").write_text(adaptive, encoding="utf-8")
    (anydpi / "ic_launcher_round.xml").write_text(adaptive, encoding="utf-8")
    print(f"PASS: Android mipmaps for {', '.join(DENSITIES)} (background {background})")


if __name__ == "__main__":
    main()
