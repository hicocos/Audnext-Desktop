"""Self-contained synthetic speech-player fixtures, no external media or credentials."""
import binascii
import ctypes as c
import io
import json
import math
import re
import struct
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


def png():
    def chunk(key, data):
        return struct.pack(">I", len(data)) + key + data + struct.pack(">I", binascii.crc32(key + data))

    rows = b"".join(b"\0" + bytes((x, 72, 145)) * 40 for x in range(64))
    return (b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", struct.pack(">2I5B", 40, 64, 8, 2, 0, 0, 0))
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
LAYOUT = {"media_version_id": V, "duration_ms": 16000,
          "tracks": [{"track_id": t, "offset_ms": i * 8000, "duration_ms": 8000,
                      "label": "第%d集" % (i + 1)} for i, t in enumerate([TRACK, TRACK2])],
          "chapters": [{"start_ms": 0, "end_ms": 8000, "title": "初遇"},
                       {"start_ms": 8000, "end_ms": 16000, "title": "归来"}]}


def respond(h, path, query, body, item, device):
    state = h.server

    def binary(content, mime, status=200, headers=None):
        h.send_response(status)
        h.send_header("Content-Type", mime)
        h.send_header("Content-Length", str(len(content)))
        for k, v in (headers or {}).items():
            h.send_header(k, v)
        h.end_headers()
        h.wfile.write(content)

    def key():
        key = uuid.UUID(h.headers["Idempotency-Key"])
        assert key.version == 4 and key not in state.keys
        state.keys.add(key)

    def lease(status="active"):
        return {"session_id": SESSION, "device_id": device, "media_version_id": V,
                "item_id": item, "state": status, "track_selection": True,
                "active_until": "2090-01-01T00:00:00Z"}

    def receipt(status, pos):
        track = pos["track_id"]
        assert 0 <= pos["track_ms"] < 8000 and pos["book_ms"] == pos["track_ms"] + (8000 if track == TRACK2 else 0)
        resource = {"track_id": track, "kind": "tracks", "resource_id": track, "url": MEDIA + "tracks/" + track,
                    "time_origin_ms": pos["book_ms"] - pos["track_ms"], "content_type": "audio/wav",
                    "length_bytes": len(AUDIO), "etag": '"sample"'}
        return h.reply(status, {"target_id": str(uuid.uuid4()), "session": lease(), "timeline": LAYOUT,
                                "position": pos, "state": "ready", "mode": "direct", "resources": [resource]})

    if path == "items/" + item:
        assert h.command == "GET"
        state.details += 1
        return h.reply(200, {"item_id": item, "title": "森林来信", "authors": [{"name": "林舟"}],
                             "narrators": [{"name": "闻溪"}], "series": [], "cover": COVER_INFO,
                             "description": "<p>森林 &amp; 海岸</p>", "availability": "available",
                             "permissions": {"play": True, "download": False}, "duration_ms": 16000,
                             "media_version_id": V, "timeline": LAYOUT})
    if path.startswith("media/" + V + "/covers/"):
        assert h.command == "GET" and path.split("/")[-2] == COVER
        size = int(path.split("/")[-1])
        assert size in (120, 480)
        state.images.add(size)
        return binary(png(), "image/png")
    if path.startswith("media/" + V + "/tracks/"):
        assert h.command == "GET" and path.split("/")[-1] in [TRACK, TRACK2]
        match = re.fullmatch(r"bytes=(\d+)-(\d+)", h.headers["Range"])
        a, b = map(int, match.groups())
        assert 0 <= a <= b < len(AUDIO) and b - a < 512 * 1024
        state.ranges += 1
        return binary(AUDIO[a:b+1], "audio/wav", 206, {
            "Content-Range": f"bytes {a}-{b}/{len(AUDIO)}", "ETag": '"sample"'})
    assert h.command == "POST"
    if path == "playback/sessions":
        key()
        data = json.loads(body)
        assert data["device_id"] == device and data["item_id"] == item and data["media_version_id"] == V
        assert data["preference"] == "auto"
        state.starts += 1
        pos = data.get("start_position", {"book_ms": 0, "track_ms": 0, "track_id": TRACK, "media_version_id": V})
        return receipt(201, pos)
    if path == "playback/sessions/" + SESSION + "/playback":
        key()
        state.seeks += 1
        return receipt(200, json.loads(body)["position"])
    if path == "playback/sessions/" + SESSION + "/close":
        assert not body
        state.closes += 1
        return h.reply(200, lease("closed"))
    raise AssertionError("unexpected media request")


def check(method, reader, item):
    ptr, text, num, ms = c.c_void_p, c.c_char_p, c.c_int32, c.c_int64

    class Status(c.Structure):
        _fields_ = [("state", num), ("position", ms), ("duration", ms), ("audible", c.c_uint64)]

    image = method("reader_thumbnail", ptr, ptr, text)(reader, item)
    size = method("image_size", num, ptr)
    assert size(image) > 0
    method("image_free", None, ptr)(image)
    album = method("reader_album", ptr, ptr, text)(reader, item)
    assert album
    try:
        assert method("album_count", num, ptr)(album) == 2
        assert method("album_offset", ms, ptr, num)(album, 1) == 8000
        assert method("album_text", text, ptr, num)(album, 2).decode() == "森林 & 海岸"
        assert size(method("album_cover", ptr, ptr)(album)) > 0
    finally:
        method("album_free", None, ptr)(album)
    play = method("reader_play", num, ptr, ms, num)
    control = method("reader_control", num, ptr, num, ms)
    status = method("reader_status", Status, ptr)

    def wait_for(test):
        for _ in range(300):
            result = status(reader)
            assert result.state >= 0, method("reader_error", text, ptr)(reader).decode()
            if test(result):
                return result
            time.sleep(.02)
        raise AssertionError("player timed out")

    assert play(reader, -1, 1)
    wait_for(lambda s: s.state == 2 and s.audible > 2400)
    assert control(reader, 1, 0)
    paused = status(reader)
    time.sleep(.08)
    assert status(reader).position == paused.position and paused.state == 3
    assert control(reader, 3, 7500) and control(reader, 2, 0)
    wait_for(lambda s: s.position > 8200 and s.audible > paused.audible)
    assert control(reader, 3, 15700)
    wait_for(lambda s: s.state == 4)
    assert control(reader, 0, 0)
    assert status(reader).state == 0
