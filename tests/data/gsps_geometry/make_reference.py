"""Reference set for presentation state geometry: rotation, horizontal flip,
displayed area and annotation points in PIXEL and DISPLAY units combined.

Written from the text of PS3.3 C.10.4 (Displayed Area), C.10.5 (Graphic
Annotation) and C.10.6 (Spatial Transformation), with numpy's own rot90 and
fliplr as the image operations. It shares no code with the library under
test. Run `python make_reference.py > reference.json` to regenerate.

- Image Rotation is clockwise, applied before Image Horizontal Flip.
- The displayed area corners are 1-based pixel numbers, both included.
- A PIXEL point (c, r) has (0, 0) at the top left corner of the top left
  pixel; it moves with its pixel.
- A DISPLAY point (u, v) is a fraction of the displayed area as shown
  (after the spatial transformation): (0, 0) top left, (1, 1) bottom right.
"""
import json

import numpy as np

COLUMNS, ROWS = 60, 40
AREAS = {"whole": None, "part": (11, 6, 50, 35)}
PIXEL_POINT = (30.5, 20.5)  # centre of pixel column 30, row 20 (0-based)
DISPLAY_POINT = (0.25, 0.7)


def image():
    r, c = np.mgrid[0:ROWS, 0:COLUMNS]
    return ((r * 7 + c * 3) % 251).astype(np.uint8)


def transform(a, rotation, flip):
    a = np.rot90(a, k=-(rotation // 90))
    return np.fliplr(a) if flip else a


def case(rotation, flip, area_name):
    area = AREAS[area_name]
    left, top, right, bottom = area if area else (1, 1, COLUMNS, ROWS)
    src = image()
    crop = src[top - 1 : bottom, left - 1 : right]
    out = transform(crop, rotation, flip)
    # Where the pixel under PIXEL_POINT lands: follow a mark through the
    # same operations.
    mark = np.zeros((ROWS, COLUMNS), dtype=np.uint8)
    mark[int(PIXEL_POINT[1]), int(PIXEL_POINT[0])] = 1
    moved = transform(mark[top - 1 : bottom, left - 1 : right], rotation, flip)
    (ys, xs) = np.nonzero(moved)
    height, width = out.shape
    return {
        "name": f"rotation {rotation} flip {int(flip)} area {area_name}",
        "rotation": rotation,
        "flip": flip,
        "area": list(area) if area else None,
        "width": int(width),
        "height": int(height),
        "pixels": out.flatten().tolist(),
        "pixel_point": list(PIXEL_POINT),
        "pixel_point_shown": [float(xs[0]) + 0.5, float(ys[0]) + 0.5],
        "display_point": list(DISPLAY_POINT),
        "display_point_shown": [DISPLAY_POINT[0] * width, DISPLAY_POINT[1] * height],
    }


def main():
    cases = [
        case(rotation, flip, area)
        for area in AREAS
        for rotation in (0, 90, 180, 270)
        for flip in (False, True)
    ]
    print(
        json.dumps(
            {"columns": COLUMNS, "rows": ROWS, "image": image().flatten().tolist(), "cases": cases},
            separators=(",", ":"),
        )
    )


if __name__ == "__main__":
    main()
