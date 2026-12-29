"""Shared WinUI/AppKit drawing benchmark. Optionally byte-compare against an older build."""
import argparse
import ctypes as c
from hashlib import sha256
from pathlib import Path
from statistics import median
from time import perf_counter

from media_fixture import png

ptr, num, flt = c.c_void_p, c.c_uint32, c.c_float


class Lens(c.Structure):
    _fields_ = [("width", num), ("height", num)] + [
        (k, flt) for k in ("scale", "left", "top", "scene_width", "scene_height", "radius", "inset")
    ] + [("role", num), ("dark", num)]


def measure(path, runs, photo):
    library = c.CDLL(str(path.resolve()))

    def api(name, result, *args):
        f = getattr(library, "aud_" + name)
        f.restype, f.argtypes = result, args
        return f

    new = api("glass_scene", ptr, num, c.c_char_p, num, num, num)
    render = api("glass_render", ptr, ptr, Lens)
    album = api("glass_album", ptr, ptr, ptr, num)
    banner = api("glass_banner", ptr, ptr, ptr, flt, num)
    release = api("glass_free", None, ptr)
    drop = api("image_free", None, ptr)
    pixels = api("glass_pixels", ptr, ptr, c.POINTER(num), c.POINTER(num))
    data = api("image_bytes", ptr, ptr)
    size = api("image_size", num, ptr)
    rows = {}

    def bench(name, create, scene=True):
        samples = []
        for i in range(runs + 1):
            start = perf_counter()
            resource = create()
            then = perf_counter()
            assert resource, name
            if i:
                samples.append(1000 * (then - start))
            else:
                w, h = num(), num()
                img = pixels(resource, c.byref(w), c.byref(h)) if scene else resource
                digest = sha256(c.string_at(data(img), size(img))).hexdigest()
            (release if scene else drop)(resource)
        rows[name] = (median(samples), digest)

    bench("login scene", lambda: new(2, None, 0, 0, 0))
    bench("day scene", lambda: new(0, None, 0, 0, 0))
    bench("cover scene", lambda: new(5, photo, len(photo), 0, 0))
    day, harbor, bay, cover = [new(i, None, 0, 0, 0) for i in (0, 2, 3)] + [new(5, photo, len(photo), 0, 0)]
    try:
        bench("album", lambda: album(day, cover, 0))
        bench("player", lambda: album(day, cover, 3))
        bench("mini", lambda: album(day, cover, 5))
        bench("home banner", lambda: banner(bay, cover, 4.8, 0))
        for name, scene, role, w, h, radius in [
                ("login", harbor, 4, 520, 624, 30), ("rail", day, 1, 216, 740, 22),
                ("settings", day, 3, 880, 608, 25), ("play bar", day, 2, 1056, 108, 26),
                ("selected", day, 17, 760, 70, 16), ("cover", cover, 19, 200, 240, 11),
                ("hover", cover, 23, 144, 144, 65), ("flight", cover, 28, 224, 288, 15),
                ("button", day, 0, 164, 50, 17), ("search", day, 10, 380, 56, 18)]:
            lens = Lens(w, h, 1, 210, 100, 1280, 800, radius, .5 if role == 28 else 5, role, 0)
            bench(name, lambda: render(scene, lens), False)
    finally:
        for scene in (day, harbor, bay, cover):
            release(scene)
    return rows


if __name__ == "__main__":
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("library", type=Path)
    p.add_argument("--compare", type=Path)
    p.add_argument("--runs", type=int, default=11)
    args = p.parse_args()
    image = png(1)
    baseline = measure(args.compare, args.runs, image) if args.compare else {}
    current = measure(args.library, args.runs, image)
    for name, (duration, digest) in current.items():
        if baseline:
            before, old_digest = baseline[name]
            same = digest == old_digest
            print(f"{name:16} {before:8.3f} -> {duration:8.3f} ms  {before / duration:5.2f}x  {'exact' if same else 'changed'}")
        else:
            print(f"{name:16} {duration:8.3f} ms  {digest[:12]}")
    if baseline:
        assert all(digest == baseline[k][1] for k, (_, digest) in current.items())
