"""Measure text/ink rows in a 2x window capture: `python3 scripts/qa/rows.py shot.png [x0 x1] [threshold]`.

Prints each horizontal ink run (y range in px and pt, height, x extent) relative to the
background sampled at (30, 300). Used to compare line heights, indents and checkbox
geometry between two captures. Needs pillow + numpy.
"""
import sys

import numpy as np
from PIL import Image

path = sys.argv[1]
x0 = int(sys.argv[2]) if len(sys.argv) > 2 else 40
x1 = int(sys.argv[3]) if len(sys.argv) > 3 else None
thr = int(sys.argv[4]) if len(sys.argv) > 4 else 90
im = np.asarray(Image.open(path).convert("RGB")).astype(int)
x1 = x1 or im.shape[1] - 30
bg = im[300, 30]
mask = np.abs(im[:, x0:x1] - bg).sum(axis=2) > thr
rows = mask.any(axis=1)
start = None
print(f"size {im.shape[1]}x{im.shape[0]} bg {bg.tolist()}")
for y, v in enumerate(list(rows) + [False]):
    if v and start is None:
        start = y
    elif not v and start is not None:
        xs = np.where(mask[start:y].any(axis=0))[0]
        print(f"y {start:4d}-{y - 1:4d} ({start / 2:6.1f}pt) h {y - start:3d}px  x {xs.min() + x0:4d}-{xs.max() + x0:4d}")
        start = None
