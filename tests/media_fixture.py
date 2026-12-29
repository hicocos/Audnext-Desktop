"""Self-contained synthetic speech-player fixtures, no external media or credentials."""
import progress_fixture as sync
import catalog_fixture as catalog
import binascii
import ctypes as c
import functools
from datetime import datetime, timedelta, timezone
import io
import json
import math
import os
from pathlib import Path
import re
import ssl
import struct
import threading
import time
import uuid
import wave
import zlib

V = "00000000-0000-4000-8000-000000000100"
COVER = "00000000-0000-4000-8000-000000000101"
TRACK = "00000000-0000-4000-8000-000000000102"
SESSION = "00000000-0000-4000-8000-000000000103"
TRACK2 = "00000000-0000-4000-8000-000000000104"
MEDIA = "/api/v1/media/" + V + "/"
COVER_INFO = {"media_version_id": V, "resource_id": COVER, "url": MEDIA + "covers/" + COVER}


# A short heading with an entity, followed by paragraphs long enough to
# exercise line wrapping and scroll preservation in both native readers.
NOTES = (
    "森林 & 海岸",
    "第一次遇见那座灯塔，是在六月的一个清晨。雾从海上漫过来，松针上挂着水珠。一只海鸟停在路牌上，朝我偏了偏头。",
    "许多年后，我又沿着这条小路回到岸边。旧邮局已经关门，信箱里却多了两封写给我的信。第一封夹着一片干枯的蕨叶，第二封只画了一张地图。",
    "地图上的线穿过整片松林，尽头是一个用铅笔画的小圆圈。退潮以后，那块地方才会露出水面。",
    "我把两封信放进口袋，朝灯塔走去。"
)
DESCRIPTION = "".join("<p>" + line.replace("&", "&amp;") + "</p>" for line in NOTES)


def artwork(i):
    resource = f"00000000-0000-4000-8000-{111 + i:012d}"
    return {"media_version_id": V, "resource_id": resource, "url": MEDIA + "covers/" + resource}


@functools.lru_cache(maxsize=16)
def png(variant=0):
    def chunk(key, data):
        return struct.pack(">I", len(data)) + key + data + struct.pack(">I", binascii.crc32(key + data))

    # A procedurally drawn woodland cover for the isolated reading fixture.
    w, h = 240, 300
    pixels = [[(39 + y * 2 // 3, 73 + y // 2, 118 + y // 4)] * w for y in range(h)]
    for y in range(32, 120):
        for x in range(90, 185):
            if (x - 138) ** 2 + (y - 80) ** 2 < 39 ** 2:
                pixels[y][x] = (255, 239, 196)
    for x in range(w):
        for depth, color in enumerate([(116, 164, 172), (63, 130, 147), (30, 95, 122), (21, 65, 91)]):
            line = 141 + depth * 27 + int(20 * math.sin(x * .026 + depth * 1.9) + 5 * math.cos(x * .06))
            for y in range(line, h):
                pixels[y][x] = color
    for center, top in [(10, 116), (43, 154), (197, 165), (229, 95), (80, 205), (154, 217)]:
        for y in range(top, h):
            d = y - top
            radius = min(34, (d % 35 + d // 2) // 3)
            for x in range(max(0, center - radius), min(w, center + radius + 1)):
                pixels[y][x] = (10, 43, 64)
    if variant >= 4:
        pixels = catalog.picture(variant)
    elif variant:
        for y in range(h):
            for x in range(w):
                if variant == 1:
                    color = (238, 143 + y // 4, 104 + y // 4)
                    if (x - 88) ** 2 + (y - 103) ** 2 < 54 ** 2: color = (255, 241, 190)
                    if y > 160 + 18 * math.sin(x / 39): color = (202, 95, 68)
                    if y > 211 - x * .18 + 18 * math.sin(x / 51): color = (143, 65, 76)
                    if y > 208 + x * .18 + 24 * math.cos(x / 68): color = (75, 45, 75)
                elif variant == 2:
                    color = (28 + y // 4, 27 + y // 6, 80 + y // 4)
                    if (x * 312 + y * 1013 + x * y) % 1348 < 4: color = (221, 222, 246)
                    b = (y - 129) + (x - 120) * .36
                    on_ring = 0.92 < (x - 120) ** 2 / 8960 + b ** 2 / 545 < 1.07
                    if on_ring: color = (215, 187, 252)
                    if (x - 120) ** 2 + (y - 129) ** 2 < 55 ** 2: color = (201, 151, 211)
                    if on_ring and b > 0: color = (248, 227, 255)
                else:
                    color = (94 + y // 2, 168 + y // 4, 180 + y // 5)
                    if y > 172: color = (26, 128, 146)
                    if y > 172 and int(y + 3 * math.sin(x / 13)) % 25 < 2: color = (121, 200, 190)
                    if 84 < y < 191 and abs(x - 149) < 11 + y // 22:
                        color = (250, 236, 183) if y // 22 % 2 else (191, 71, 53)
                    if 65 < y <= 84 and abs(x - 149) < y - 65: color = (39, 60, 78)
                    if y > 203 + 28 * math.cos(x / 44): color = (23, 69, 88)
                pixels[y][x] = color
    rows = b"".join(b"\0" + bytes(v for pixel in row for v in pixel) for row in pixels)
    return (b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", struct.pack(">2I5B", w, h, 8, 2, 0, 0, 0))
            + chunk(b"IDAT", zlib.compress(rows)) + chunk(b"IEND", b""))


def wav():
    buf = io.BytesIO()
    with wave.open(buf, "wb") as out:
        out.setnchannels(1)
        out.setsampwidth(2)
        out.setframerate(24000)
        out.writeframes(b"".join(struct.pack("<h", int(math.sin(n * 0.06) * 8000)) for n in range(24000 * 8)))
    return buf.getvalue()


AUDIO = wav()


def layout(track_ms):
    return {"media_version_id": V, "duration_ms": 2 * track_ms,
            "tracks": [{"track_id": t, "offset_ms": i * track_ms, "duration_ms": track_ms,
                        "label": "第%d集" % (i + 1)} for i, t in enumerate([TRACK, TRACK2])],
            "chapters": [{"start_ms": 0, "end_ms": track_ms, "title": "初遇"},
                         {"start_ms": track_ms, "end_ms": 2 * track_ms, "title": "归来"}]}


LAYOUT = layout(8000)


def respond(h, path, query, body, item, device):
    state = h.server
    track_ms = getattr(state, "track_ms", 8000)
    audio = state.codec["data"] if state.codec else AUDIO
    mime = state.codec["mime"] if state.codec else "audio/wav"

    def binary(content, mime, status=200, headers=None):
        try:
            h.send_response(status)
            h.send_header("Content-Type", mime)
            h.send_header("Content-Length", str(len(content)))
            for k, v in (headers or {}).items():
                h.send_header(k, v)
            h.end_headers()
            if status == 206 and (rate := getattr(state, "audio_rate", 0)):
                # Pace actual bytes so a slow, healthy stream still makes progress.
                for offset in range(0, len(content), 8192):
                    part = content[offset:offset + 8192]
                    time.sleep(len(part) / rate)
                    h.wfile.write(part)
            else:
                h.wfile.write(content)
        except (BrokenPipeError, ConnectionResetError, ConnectionAbortedError, ssl.SSLEOFError):
            # The native fixture navigates before all off-screen covers
            # arrive. Abandoning those GETs is intentional. Album artwork,
            # normal media and every other endpoint still have to finish.
            if (state.native_download and path.startswith("media/" + V + "/covers/")
                    and path.endswith(("/120", "/240"))):
                h.close_connection = True
                return
            # The negative media test rejects a changed ETag at the headers.
            if not headers or headers.get("ETag") != '"changed"':
                raise

    def key():
        key = uuid.UUID(h.headers["Idempotency-Key"])
        assert key.version == 4
        if path in state.retry:
            assert (key, body) == state.retry.pop(path), "a playback retry must repeat the exact key and body"
            state.retried.add(path)
            if state.fault == "cannot-start" and state.failed_starts < 2:
                state.retry[path] = (key, body)
            return False
        assert key not in state.keys
        state.keys.add(key)
        if state.exercise_conflict and path not in state.retried:
            state.retry[path] = (key, body)
            if path.endswith("/renew"):
                # The server committed the operation but the response was cut off.
                h.send_response(200)
                h.send_header("Content-Length", "200")
                h.end_headers()
                h.wfile.write(b'{"state":"active"')
                h.close_connection = True
            elif path.endswith("/playback"):
                # A clean TLS shutdown can still truncate the HTTP response.
                # The exact target selection and idempotency key must survive.
                h.close_connection = True
                h.connection.settimeout(2)
                try:
                    h.connection.unwrap()
                except OSError:
                    pass  # A peer can close without acknowledging close_notify.
            else:
                h.reply(503, {"code": "TEMPORARY_UNAVAILABLE"})
            return True
        if state.fault == "cannot-start":
            state.retry[path] = (key, body)
        return False

    def lease(status="active"):
        return {"branch_id": state.branch, "initial_base_revision": state.base if state.downloads else 7,
                "start_position": state.start_position, "branch_mode": "progress", "sync_deadline_at": "2090-01-02T00:00:00Z",
                "session_id": SESSION, "device_id": device, "media_version_id": V,
                "item_id": item, "state": status, "track_selection": True,
                "active_until": "2090-01-01T00:00:00Z"}

    def receipt(status, pos, *, same_target=False):
        track = pos["track_id"]
        assert 0 <= pos["track_ms"] < track_ms and pos["book_ms"] == pos["track_ms"] + (track_ms if track == TRACK2 else 0)
        resource = {"track_id": track, "kind": "tracks", "resource_id": track, "url": MEDIA + "tracks/" + track,
                    "time_origin_ms": pos["book_ms"] - pos["track_ms"], "content_type": mime,
                    "length_bytes": len(audio), "etag": '"sample"'}
        if state.codec and "manifest" in state.codec:
            resource.update({"kind": "manifests", "track_id": None, "length_bytes": None, "etag": None,
                             "resource_id": SESSION, "url": MEDIA + "manifests/" + SESSION,
                             "window_end_ms": resource["time_origin_ms"] + track_ms})
        elif mime == "audio/mp4":
            resource.update({"kind": "artifacts", "url": MEDIA + "artifacts/" + track})
        if not same_target:
            state.target = str(uuid.uuid4())
        return h.reply(status, {"target_id": state.target, "session": lease(), "timeline": layout(track_ms),
                                "position": pos, "state": "ready", "mode": "direct", "resources": [resource]})

    if path == "items/" + item:
        assert h.command == "GET"
        if state.exercise_conflict and "detail" not in state.album_requests:
            state.album_requests.add("detail")
            state.album_gate.wait()
        if not state.conflict or state.resolved:
            state.details += 1
        return h.reply(200, {"item_id": item, "title": "森林来信", "authors": [{"name": "林舟"}],
                             "narrators": [{"name": "闻溪"}], "series": [], "cover": COVER_INFO,
                             "description": DESCRIPTION, "availability": "available",
                             "permissions": {"play": state.downloads or state.details != 2,
                                             "download": state.downloads and state.fault != "grant"}, "duration_ms": 2 * track_ms,
                             "media_version_id": V, "timeline": layout(track_ms)})
    if path.startswith("media/" + V + "/covers/"):
        resources = [COVER] + [artwork(i)["resource_id"] for i in range(1, 14)]
        assert h.command == "GET" and path.split("/")[-2] in resources
        variant = resources.index(path.split("/")[-2])
        size = int(path.split("/")[-1])
        assert size in (120, 240, 480)
        state.images.add(size)
        if state.exercise_conflict and size == 480 and "cover" not in state.album_requests:
            state.album_requests.add("cover")
            state.album_gate.wait()
        if state.exercise_conflict and (state.test_root / "hold-covers").exists():
            state.held_covers += 1
            if state.held_covers == 4:
                (state.test_root / "held-covers").touch()
            assert state.cover_release.wait(4), "four old images blocked the next page"
            h.close_connection = True
            return
        if state.exercise_conflict and state.held_covers == 4:
            state.cover_release.set()
            mode = state.test_root / "cover-mode"
            if mode.exists():
                if mode.read_text() == "denied":
                    assert h.headers.get("If-None-Match")
                    return h.reply(403, {"code":"FORBIDDEN"})
                assert not h.headers.get("If-None-Match")
                return binary(png(variant), "image/png", headers={"ETag":'"private"', "Cache-Control":"private, no-store"})
        if state.cover_gate is not None and state.parallel_covers < 4:
            state.parallel_covers += 1
            order = state.cover_gate.wait()
            time.sleep(.025 * order)  # some old requests finish after the new cookie arrives
            return h.reply(401, {"code": "UNAUTHORIZED"})
        if state.exercise_conflict and state.details and size == 240:
            time.sleep(.40)  # A slow cover must not block the transport controls.
        tag = f'"art-{variant}-{size}"'
        headers = {"ETag": tag, "Cache-Control": "private, no-cache"}
        if h.headers.get("If-None-Match"):
            assert h.headers["If-None-Match"] == tag
            state.revalidated.add(size)
            return binary(b"", "image/png", 304, headers)
        return binary(png(variant), "image/png", headers=headers)
    if path == "media/" + V + "/manifests/" + SESSION:
        assert h.command == "GET" and "Range" not in h.headers
        return binary(state.codec["manifest"], mime)
    if path.startswith("media/" + V + "/segments/"):
        assert h.command == "GET"
        state.ranges += 1
        return binary(state.codec["segments"]["/api/v1/" + path], "audio/mp4")
    if path.startswith(("media/" + V + "/tracks/", "media/" + V + "/artifacts/")):
        assert h.command == "GET" and path.split("/")[-1] in [TRACK, TRACK2]
        match = re.fullmatch(r"bytes=(\d+)-(\d+)", h.headers["Range"])
        a, b = map(int, match.groups())
        assert 0 <= a <= b < len(audio) and b - a < 512 * 1024
        state.ranges += 1
        if state.exercise_conflict and state.ranges == 1:
            state.fault_range = (path, a, b)
            # Drop TLS midway through the headers, before reqwest can supply
            # a response body. Do not send a TLS close_notify on this path.
            h.wfile.write(b"HTTP/1.1 206 Partial Content\r\nContent-Type: audio/wav\r\n")
            h.close_connection = True
            return
        if state.exercise_conflict and state.ranges in (2, 3):
            assert state.fault_range == (path, a, b)
            if state.ranges == 2:
                return binary(audio[a:a+8], mime, 206, {
                    "Content-Range": f"bytes {a}-{b}/{len(audio)}", "ETag": '"sample"'})
        if state.stall_next and a == 0:
            # Hold the first GET until its replacement arrives. Stall before
            # headers on the first track and after a few bytes on the second.
            if path not in state.stalled:
                retry = threading.Event()
                state.stalled[path] = (b, retry)
                if path.endswith(TRACK2):
                    h.send_response(206)
                    h.send_header("Content-Length", str(b + 1))
                    h.send_header("Content-Range", f"bytes 0-{b}/{len(audio)}")
                    h.send_header("ETag", '"sample"')
                    h.end_headers()
                    h.wfile.write(audio[:8])
                h.close_connection = True
                assert retry.wait(6), "stalled range was not retried"
                return
            end, retry = state.stalled[path]
            assert end == b and not retry.is_set()
            retry.set()
        if state.stall_next and path.endswith(TRACK) and a > 0:
            # A slow but progressing response takes more than three seconds.
            # It must finish with no second GET for the same bytes.
            assert not state.trickled
            state.trickled = True
            h.send_response(206)
            h.send_header("Content-Length", str(b - a + 1))
            h.send_header("Content-Range", f"bytes {a}-{b}/{len(audio)}")
            h.send_header("ETag", '"sample"')
            h.end_headers()
            size = b - a + 1
            for part in range(9):
                if part:
                    time.sleep(.45)
                h.wfile.write(audio[a + size * part // 9:a + size * (part + 1) // 9])
            return
        if state.stall_next and path.endswith(TRACK2) and a > 0:
            # Hold a response open after the decoder has queued the first
            # part. A seek must be able to start before this request finishes.
            state.stall_next = False
            h.send_response(206)
            h.send_header("Content-Type", mime)
            h.send_header("Content-Length", str(b - a + 1))
            h.send_header("Content-Range", f"bytes {a}-{b}/{len(audio)}")
            h.send_header("ETag", '"sample"')
            h.end_headers()
            h.wfile.write(audio[a:a+8])
            state.media_stall.touch()
            assert state.resume_seek.wait(4), "stale range blocked the new target"
            h.close_connection = True
            return
        if not state.downloads and state.details == 4:
            return h.reply(403, {"code": "FORBIDDEN", "message": "do not display"})
        etag = '"changed"' if not state.downloads and state.details == 3 else '"sample"'
        return binary(audio[a:b+1], mime, 206, {
            "Content-Range": f"bytes {a}-{b}/{len(audio)}", "ETag": etag})
    if path == "playback/sessions/" + SESSION + "/playback" and h.command == "GET":
        assert query.get("target_id") == [state.target]
        assert state.renewed and state.pending_position
        if state.exercise_conflict and "ready" not in state.retried:
            state.retried.add("ready")
            return h.reply(502, {"code": "TEMPORARY_UNAVAILABLE"})
        pos = state.pending_position
        state.pending_position = None
        return receipt(200, pos, same_target=True)
    assert h.command == "POST"
    if path == "playback/sessions/" + SESSION + "/renew":
        if key():
            return
        assert not body
        state.renewed = True
        return h.reply(200, lease())
    if path == "playback/sessions":
        if key():
            return
        data = json.loads(body)
        assert data["device_id"] == device and data["item_id"] == item and data["media_version_id"] == V
        assert data["capabilities"]["hls"]
        if state.fault == "no-original":
            assert data["preference"] == "direct_only" and data["capabilities"]["formats"]
            return h.reply(409, {"code": "DIRECT_UNSUPPORTED"})
        assert data["preference"] == "auto"
        if state.fault == "hls-busy":
            assert not data["capabilities"]["formats"]
            return h.reply(429, {"code": "QUOTA_EXCEEDED", "details": {"reason": "playback"}})
        assert data["capabilities"]["formats"]
        if state.fault == "cannot-start":
            state.failed_starts += 1
            return h.reply(503, {"code": "TEMPORARY_UNAVAILABLE"})
        if state.fault == "playback-full":
            return h.reply(429, {"code": "QUOTA_EXCEEDED", "details": {"reason": "playback"}})
        state.starts += 1
        pos = data.get("start_position", {"book_ms": 0, "track_ms": 0, "track_id": TRACK, "media_version_id": V})
        state.branch = sync.BRANCH if state.downloads or state.details == 1 else str(uuid.uuid4())
        if state.downloads:
            state.branch = str(uuid.uuid4())
            state.branch_start = len(state.synchronized)
            if state.fault == "moved":
                pos = {**pos, "book_ms": 2600, "track_ms": 2600}
        state.start_position = pos
        if state.downloads or state.details > 2:
            return receipt(201, pos)
        state.pending_position = pos
        state.target = str(uuid.uuid4())
        state.renewed = False
        short = lease()
        short["active_until"] = (datetime.now(timezone.utc) + timedelta(seconds=2.8)).isoformat().replace("+00:00", "Z")
        return h.reply(201, {"target_id": state.target, "session": short, "timeline": layout(track_ms),
                             "position": pos, "state": "preparing", "retry_after_seconds": 2})
    if path == "playback/sessions/" + SESSION + "/playback":
        if key():
            return
        data = json.loads(body)
        assert not data.get("force_transcode"), "transport errors must never trigger a transcode"
        if "if_target_id" in data:
            assert data["if_target_id"] == state.target
            state.conditional += 1
        state.seeks += 1
        if state.exercise_conflict:
            if data["position"]["book_ms"] == 7500:
                state.stall_next = True
            elif data["position"]["book_ms"] == 15700:
                assert state.media_stall.exists()
                state.resume_seek.set()
        return receipt(200, data["position"])
    if path == "playback/sessions/" + SESSION + "/close":
        assert not body
        state.closes += 1
        return h.reply(200, lease("closed"))
    raise AssertionError("unexpected media request")


class Progress(c.Structure):
    _fields_ = [("state", c.c_int32), ("speed", c.c_uint32), ("local", c.c_int64),
                ("remote", c.c_int64), ("token", c.c_uint64)]


def wait_for_jacket(method, reader, album):
    """Keep the real-cover assertion when the directory wins the race."""
    ptr, num = c.c_void_p, c.c_int32
    cover = method("album_cover", ptr, ptr)
    deadline = time.monotonic() + 5
    while not cover(album):
        method("album_free", None, ptr)(album)
        poll = method("reader_poll_album", ptr, ptr, c.POINTER(num))
        pending = num()
        while not (album := poll(reader, c.byref(pending))):
            assert pending.value and time.monotonic() < deadline, "album jacket was not delivered"
            time.sleep(.01)
    return album


def check(method, reader, item, negative):
    ptr, text, num, ms = c.c_void_p, c.c_char_p, c.c_int32, c.c_int64

    class Status(c.Structure):
        _fields_ = [("state", num), ("position", ms), ("duration", ms), ("audible", c.c_uint64)]

    image = method("reader_thumbnail", ptr, ptr, text)(reader, item)
    size = method("image_size", num, ptr)
    assert size(image) > 0
    method("image_free", None, ptr)(image)
    image = method("reader_thumbnail", ptr, ptr, text)(reader, item)
    assert size(image) > 0
    method("image_free", None, ptr)(image)
    album = method("reader_album", ptr, ptr, text)(reader, item)
    assert album
    album = wait_for_jacket(method, reader, album)
    try:
        assert method("album_count", num, ptr)(album) == 2
        assert method("album_offset", ms, ptr, num)(album, 1) == 8000
        assert method("album_chapter_end", ms, ptr, num)(album, 1) == 16000
        matches = method("chapter_matches", num, num, text, text)
        assert matches(107, b"Quiet Shore", b"2,104-110")
        assert matches(107, b"Quiet Shore", b"shore") and not matches(110, b"Shore", b"10")
        assert method("album_text", text, ptr, num)(album, 2).decode() == "\n".join(NOTES)
        source = method("album_cover", ptr, ptr)(album)
        assert size(source) > 0 and method("album_jacket", ptr, ptr)(album) == source
    finally:
        method("album_free", None, ptr)(album)
    play = method("reader_play", num, ptr, ms, num)
    control = method("reader_control", num, ptr, num, ms)
    status = method("reader_status", Status, ptr)
    snapshot = method("reader_status_levels", Status, ptr, c.POINTER(c.c_uint64))
    levels = c.c_uint64(1)
    assert snapshot(None,c.byref(levels)).state == -1 and levels.value == 0

    def wait_for(test, attempts=300):
        for _ in range(attempts):
            result = status(reader)
            assert result.state >= 0, method("reader_error", text, ptr)(reader).decode()
            if test(result):
                return result
            time.sleep(.02)
        raise AssertionError("player timed out")

    class Rate(c.Structure):
        _fields_ = [("token", c.c_uint64), ("percent", num), ("standard", num), ("independent", num)]

    rate = method("reader_rate", Rate, ptr, num)
    apply_rate = method("reader_apply_rate", num, ptr, num, c.c_uint64, num, num)
    speed = method("reader_speed", num, ptr, num)
    progress = method("reader_progress", Progress, ptr, num)
    sync_action = method("reader_sync", num, ptr, num, c.c_uint64)
    assert progress(reader, 0).speed == 100 and not speed(reader, 111)
    assert speed(reader, 200) and progress(reader, 0).speed == 200
    assert play(reader, -1, 1)
    before = wait_for(lambda s: s.state == 2 and s.audible > 2400)
    if negative:
        class Delivery(c.Structure):
            _fields_ = [("route", num), ("buffered", num)]
        delivery = method("reader_delivery", Delivery, ptr)
        wait_for(lambda s: delivery(reader).buffered > 4500)
        actual = delivery(reader)
        assert actual.route == 1 and actual.buffered > 4000
        print("Double-speed playback preloaded more than 4.5 s of media without delaying startup")
        page = method("reader_page", ptr, ptr, num, text, num)
        current = method("reader_is_current", num, ptr)
        assert current(reader)
        shelf = page(reader, 0, b"", 0)
        assert shelf and not current(reader)
        other = method("page_item_id", text, ptr, num)(shelf, 0)
        method("page_free", None, ptr)(shelf)
        detail = method("reader_album", ptr, ptr, text)(reader, other)
        assert detail and not current(reader)
        method("album_free", None, ptr)(detail)
        assert not play(reader, -1, 1)
        active_rate = rate(reader, 1)
        other_rate = rate(reader, 0)
        from assist_fixture import Rule
        playing_skip = method("reader_playing_skip", Rule, ptr, c.c_uint64)
        save_skip = method("reader_set_playing_skip", num, ptr, c.c_uint64, ms, num, num)
        playing = playing_skip(reader, active_rate.token)
        assert playing.state == 0 and playing_skip(reader, other_rate.token).state == -1
        assert not save_skip(reader, other_rate.token, playing.revision, 20, 0)
        assert save_skip(reader, active_rate.token, playing.revision, 0, 0)
        assert playing_skip(reader, active_rate.token).revision == playing.revision + 1
        assert not save_skip(reader, active_rate.token, playing.revision, 10, 10)
        assert not current(reader) and rate(reader, 0).token == other_rate.token
        assert active_rate.token != other_rate.token and not apply_rate(reader, 0, active_rate.token, 145, 1)
        assert apply_rate(reader, 0, other_rate.token, 135, 1)
        assert rate(reader, 0).independent and progress(reader, 0).speed == 135
        assert rate(reader, 1).percent == 200 and rate(reader, 1).standard == 200
        assert not apply_rate(reader, 0, other_rate.token, 110, 0)
        assert apply_rate(reader, 0, other_rate.token, 135, 2) and rate(reader, 0).percent == 200
        wait_for(lambda s: s.state == 2 and s.audible > before.audible + 1000)
        restored = method("reader_reopen", ptr, ptr)(reader)
        assert restored and current(reader)
        assert method("album_text", text, ptr, num)(restored, 0).decode() == "森林来信"
        method("album_free", None, ptr)(restored)
        search = page(reader, 2, "森林".encode(), 0)
        assert search and not current(reader)
        method("page_free", None, ptr)(search)
        restored = method("reader_reopen", ptr, ptr)(reader)
        assert restored and current(reader)
        method("album_free", None, ptr)(restored)
        print("Playback continued through shelf, restricted detail, search and return")
        start_image = method("reader_request_thumbnail", c.c_uint64, ptr, text)
        poll_image = method("reader_poll_thumbnail", ptr, ptr, c.c_uint64, c.POINTER(num))
        ticket = start_image(reader, item)
        assert ticket and ticket == start_image(reader, item)
        pending = num()
        assert not poll_image(reader, ticket, c.byref(pending)) and pending.value
    assert control(reader, 1, 0)
    paused = status(reader)
    levels.value = 1
    assert snapshot(reader,c.byref(levels)).position == paused.position and levels.value == 0
    time.sleep(.08)
    assert status(reader).position == paused.position and paused.state == 3
    if negative:
        assert not poll_image(reader, ticket, c.byref(pending)) and pending.value
        for _ in range(80):
            image = poll_image(reader, ticket, c.byref(pending))
            if not pending.value:
                break
            time.sleep(.02)
        assert size(image) > 0
        method("image_free", None, ptr)(image)
        assert not poll_image(reader, ticket, c.byref(pending)) and not pending.value
        print("Slow thumbnail did not block pause, ticket consumed once")
    assert speed(reader, 150) and progress(reader, 0).speed == 150
    assert control(reader, 3, 7500) and control(reader, 2, 0)
    # The negative fixture also stalls two reads and trickles one across
    # this boundary. The normal format matrix keeps its six-second budget.
    wait_for(lambda s: s.position > 8200 and s.audible > paused.audible, 900 if negative else 300)
    if negative:
        stall = Path(os.environ["XDG_DATA_HOME"]) / "held-range"
        wait_for(lambda s: stall.exists())
        assert delivery(reader).buffered > 0
        started = time.monotonic()
    assert control(reader, 3, 15700)
    wait_for(lambda s: s.state == 4)
    if negative:
        elapsed = time.monotonic() - started
        assert elapsed < 2.5, elapsed
        print(f"Seek during a stalled audio response and playback to end took {elapsed:.2f} s")
    assert control(reader, 0, 0)
    if negative:
        assert playing_skip(reader, active_rate.token).state == -1
        assert not save_skip(reader, active_rate.token, playing.revision + 1, 15, 0)
        print("Playing-book skip rules preserved the open album and rejected stale revisions, other books and stopped playback")
    assert status(reader).state == 0
    if negative:
        assert sync_action(reader, 0, 0)
        for _ in range(200):
            info=progress(reader, 1)
            if info.state == 3:
                assert info.remote == 2000 and info.token
                assert not sync_action(reader, 1, info.token + 1)
                panel = method("reader_panel", text, ptr, text, text, text, ms)
                summary = json.loads(panel(reader, b"sync.center", b"", b"", 0))
                assert "本机进度冲突 1 项" in summary["rows"][0]["info"]
                conflicts = json.loads(panel(reader, b"sync.conflicts", b"", b"", 0))
                assert "本机" in conflicts["rows"][0]["info"]
                review = json.loads(panel(reader, b"sync.inspect", sync.CONFLICT.encode(), b"", 0))
                key = next(a["key"].encode() for a in review["actions"] if a["action"] == "sync.position")
                assert not panel(reader, b"sync.position", key, b"01:00", 0)
                draft = json.loads(panel(reader, b"sync.position", key, b"0:12.345", 0))
                assert "00:00:12.345" in draft["rows"][0]["info"]
                assert not panel(reader, b"sync.apply", key, b"", 0)
                assert sync_action(reader, 2, info.token)
                break
            time.sleep(.02)
        else:
            raise AssertionError("missing conflict")
        for _ in range(200):
            if progress(reader, 1).state == 4:
                break
            time.sleep(.02)
        else:
            raise AssertionError("unresolved conflict")
        for expected in ["暂无播放权限", "音频范围或版本不匹配", "站点拒绝访问"]:
            album = method("reader_album", ptr, ptr, text)(reader, item)
            assert album
            restriction = method("album_text", text, ptr, num)(album, 3).decode()
            method("album_free", None, ptr)(album)
            if restriction:
                assert restriction == expected and not play(reader, -1, 1)
                continue
            assert play(reader, -1, 1)
            for _ in range(150):
                failed = status(reader)
                assert failed.audible == 0
                if failed.state < 0:
                    assert expected in method("reader_error", text, ptr)(reader).decode()
                    break
                time.sleep(.02)
            else:
                raise AssertionError("invalid media was accepted")
            assert control(reader, 0, 0)
