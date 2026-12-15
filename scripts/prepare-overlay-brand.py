"""Refresh the embedded F9/F10 artwork from the project logo. Optional: Pillow.

The Rust build needs neither Python nor a PNG decoder; the checked-in atlas
contains two tightly cropped, premultiplied RGBA images, in this order.
"""

from pathlib import Path
import zlib

from PIL import Image

root = Path(__file__).resolve().parents[1]
logo = Image.open(root / ".github/assets/logo-dark.png").convert("RGBA")
if logo.size != (1560, 610):
    raise ValueError("Check the crop rectangles against the new logo first")


def sprite(bounds, size):
    image = logo.crop(bounds)
    # The web logo includes a wide translucent halo. Remove its faint
    # background so it doesn't leave a rectangular seam on the small HUD.
    alpha = image.getchannel("A").point(lambda a: max(0, a - 16) * 255 / 239)
    image.putalpha(alpha)
    return image.convert("RGBa").resize(size, Image.Resampling.LANCZOS).tobytes()


bird = sprite((618, 16, 942, 286), (144, 120))
name = sprite((364, 384, 1192, 476), (432, 48))
atlas = root / "crates/kn-gpu/src/overlay/kestrel.rgba.z"
atlas.write_bytes(zlib.compress(bird + name, level=9))
