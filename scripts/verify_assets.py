"""Verifica que las capturas no estén vacías y que el GIF sea válido y liviano."""
from pathlib import Path
from PIL import Image, ImageStat

ROOT = Path(__file__).resolve().parents[1]
ASSETS = ROOT / "docs" / "assets"
REQUIRED_PNGS = ["01-mapa-principal.png", "02-medicion-area.png", "03-ficha-area.png"]
failures = []
for name in REQUIRED_PNGS:
    path = ASSETS / name
    if not path.exists():
        failures.append(f"falta {name}")
        continue
    with Image.open(path) as img:
        w, h = img.size
        stddev = sum(ImageStat.Stat(img.convert("RGB")).stddev)
        size = path.stat().st_size
        print(f"{name}: {w}x{h} {size} bytes stddev={stddev:.1f}")
        if w < 1000 or h < 600 or stddev < 12 or size < 20_000:
            failures.append(f"{name}: dimensiones/contraste/tamaño insuficientes")
gif = ASSETS / "demo-sigm.gif"
if not gif.exists():
    failures.append("falta demo-sigm.gif")
else:
    with Image.open(gif) as img:
        frames = getattr(img, "n_frames", 1)
        print(f"demo-sigm.gif: frames={frames} {gif.stat().st_size} bytes {img.size}")
        if frames < 8 or img.width < 640 or gif.stat().st_size > 8_000_000:
            failures.append("GIF inválido (frames/ancho/tamaño)")
if failures:
    raise SystemExit("\n".join(failures))
print("assets OK")
