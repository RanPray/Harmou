"""Fail the firmware job when its last captured screen is almost entirely black."""

import sys
from pathlib import Path

frames = sorted(Path(sys.argv[1]).glob("seen-*.ppm"))
if not frames:
    sys.exit("HarmonyOS submitted no readable frames")

frame = frames[-1]
magic, dimensions, depth, rgb = frame.read_bytes().split(b"\n", 3)
width, height = map(int, dimensions.split())
if magic != b"P6" or depth != b"255" or len(rgb) != width * height * 3:
    sys.exit(f"Invalid RGB frame: {frame.name}")

# A bright icon or status strip alone should not pass. This is a black-screen
# check. The separate boot and screenshot evidence determines which UI appeared.
lit = sum(max(r, g, b) >= 24 for r, g, b in zip(rgb[::3], rgb[1::3], rgb[2::3]))
coverage = lit / (width * height)
print(f"{frame.name}: {coverage:.1%} of pixels above black")
if coverage < 0.05:
    sys.exit("The final HarmonyOS frame is still almost entirely black")
