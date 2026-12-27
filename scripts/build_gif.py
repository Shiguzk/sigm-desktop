"""Ensambla los frames de captura en docs/assets/demo-sigm.gif."""
from pathlib import Path
from PIL import Image

ROOT = Path(__file__).resolve().parents[1]
FRAMES = Path(r"E:\Temp\opencode\sigm-gif-frames")
OUT = ROOT / "docs" / "assets" / "demo-sigm.gif"
MAX_WIDTH = 960
MAX_BYTES = 8_000_000

files = sorted(FRAMES.glob("frame-*.png"))
if len(files) < 8:
    raise SystemExit(f"faltan frames: {len(files)}")
images = []
for path in files:
    img = Image.open(path).convert("RGB")
    if img.width > MAX_WIDTH:
        ratio = MAX_WIDTH / img.width
        img = img.resize((MAX_WIDTH, int(img.height * ratio)), Image.LANCZOS)
    images.append(img.quantize(colors=128, method=Image.Quantize.MEDIANCUT, dither=Image.Dither.NONE))
OUT.parent.mkdir(parents=True, exist_ok=True)
for duration in (750, 600, 450):
    images[0].save(
        OUT,
        save_all=True,
        append_images=images[1:],
        duration=duration,
        loop=0,
        optimize=True,
        disposal=2,
    )
    if OUT.stat().st_size <= MAX_BYTES:
        break
if OUT.stat().st_size > MAX_BYTES:
    raise SystemExit(f"GIF demasiado grande: {OUT.stat().st_size} bytes")
print(f"GIF {OUT} frames={len(images)} bytes={OUT.stat().st_size}")
