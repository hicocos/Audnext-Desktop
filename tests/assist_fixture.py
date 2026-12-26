"""Synthetic skip-settings endpoint and output-clock assertions."""
import ctypes as c
import json
import tempfile
from pathlib import Path
import time
import uuid


def settings(h, body, item):
    s = h.server
    if h.command == "GET":
        assert not body
        return h.reply(200, s.skip)
    assert h.command == "PUT" and h.headers["Content-Type"] == "application/json"
    key = h.headers["Idempotency-Key"]
    assert uuid.UUID(key).version == 4
    if key in s.skip_keys:
        original, response = s.skip_keys[key]
        assert original == body
        s.replayed_skip = True
        return h.reply(200, response)
    request = json.loads(body)
    assert set(request) == {"intro_seconds", "outro_seconds", "expected_revision"}
    assert all(type(request[k]) is int and 0 <= request[k] <= 180 for k in ("intro_seconds", "outro_seconds"))
    if request.pop("expected_revision") != s.skip["revision"]:
        return h.reply(409, {"code": "REVISION_MISMATCH"})
    s.skip = dict(item_id=item, revision=s.skip["revision"] + 1, **request)
    s.skip_keys[key] = (body, s.skip.copy())
    if s.fault == "lost-skip":
        return h.reply(503, {"code": "TEMPORARY_UNAVAILABLE"})
    return h.reply(200, s.skip)


class Rule(c.Structure):
    _fields_ = [("revision", c.c_int64), ("intro", c.c_uint32), ("outro", c.c_uint32), ("state", c.c_int32)]


class Timer(c.Structure):
    _fields_ = [("mode", c.c_int32), ("seconds", c.c_uint32), ("end", c.c_int64),
                ("chapters", c.c_uint32), ("finish", c.c_int32), ("fade", c.c_uint32)]


class Volume(c.Structure):
    _fields_ = [("percent", c.c_uint32), ("muted", c.c_int32), ("disconnected", c.c_int32)]


class Repeat(c.Structure):
    _fields_ = [(key, c.c_int64) for key in ("start", "end", "chapter_start", "chapter_end", "lower", "upper")]
    _fields_ += [("count", c.c_uint32), ("current", c.c_uint32)]


def captions(method, reader, control, album):
    ptr, text, num, ms = c.c_void_p, c.c_char_p, c.c_int32, c.c_int64

    class Meta(c.Structure):
        _fields_ = [("token", text), ("name", text), ("origin", ms), ("limit", ms), ("shift", ms),
                    ("track", num), ("tracks", num), ("count", num), ("preview", num)]

    class Cue(c.Structure):
        _fields_ = [("text", text), ("start", ms), ("end", ms), ("index", num)]

    change = method("reader_captions", ptr, ptr, text, num, ms, text, text, num)
    meta = method("captions_meta", Meta, ptr)
    cue = method("captions_cue", Cue, ptr, num)
    release = method("captions_free", None, ptr)
    source = "[offset:100]\n[00:00.10][00:03.10]示例\n[00:06.10]第二句".encode("gb18030")

    def act(key, op=0, arg=0, data=b"", fail=False):
        result = change(reader, key, op, arg, b"sample.lrc", data, len(data))
        if fail:
            assert not result
            return
        assert result, method("reader_error", text, ptr)(reader)
        try:
            m = meta(result)
            lines = []
            for i in range(m.count):
                row = cue(result, i)
                lines.append((row.text.decode(), row.start, row.end))
            return m.token, m.track, m.preview, lines
        finally:
            release(result)

    token, track, _, rows = act(album, arg=1)
    assert track == 1 and not rows
    token, _, preview, rows = act(token, 1, data=source)
    assert preview and rows[0] == ("示例", 0, 3000)
    assert control(reader, 3, 9000)
    act(token, 2, fail=True)  # old picker after a track transition
    token, track, _, rows = act(album, arg=-1)
    assert track == 2 and not rows
    token, _, _, _ = act(token, 1, data=source)
    token, _, _, _ = act(token, 2)
    token, _, _, rows = act(token, 4, -500)
    assert rows[0] == ("示例", 8000, 10500) and rows[-1][2] == 15500
    act(token, 4, 9000, fail=True)
    token, _, _, saved = act(album, arg=-1)
    assert rows == saved
    panel = method("reader_panel", text, ptr, text, text, text, ms)
    assert json.loads(panel(reader,b"subtitles",b"",b"",0))["rows"][1]["title"] == "sample.lrc"
    save = json.loads(panel(reader,b"cue.export",token,b"",0))
    assert save["navigate"] == "save" and save["flags"] == 1
    with tempfile.TemporaryDirectory() as folder:
        output = Path(folder) / "fixture.srt"
        assert panel(reader,b"export.save",save["next"].encode(),str(output).encode(),0)
        assert "00:00:00,000 --> 00:00:02,500" in output.read_text(encoding="utf-8")
    assert not act(token, 5)[-1]
    assert not act(album, arg=0)[-1]
    assert control(reader, 3, 1000)
    print("Local caption preview, stale selection, GB18030, bounded calibration and deletion passed")


def check(method, reader, server, wait, play, audio, control, album):
    ptr, num, ms = c.c_void_p, c.c_int32, c.c_int64
    save = method("reader_set_skip", num, ptr, ms, num, num)
    skip = method("reader_skip", Rule, ptr)
    timer = method("reader_sleep", Timer, ptr)
    arm = method("reader_set_sleep", num, ptr, num, num, num, num)
    chapter = method("reader_chapter", num, ptr, ms, num)
    volume = method("reader_volume", Volume, ptr)
    level = method("reader_set_volume", num, ptr, num, num)
    repeat = method("reader_repeat", Repeat, ptr)
    segment = method("reader_set_repeat", num, ptr, ms, ms, num)
    parse = method("parse_timestamp", ms, c.c_char_p)
    assert parse(b"30") == 30000 and parse(b"12:03.40") == 723400
    assert parse(b"100:59:59.001") == 363599001
    for invalid in (b".99", b"00:60", b"3:2:1:0", b"-1", b"1.0001", b"9" * 24):
        assert parse(invalid) == -1
    assert not level(reader, 105, 0) and level(reader, 75, 1)
    assert volume(reader).percent == 75 and volume(reader).muted == 1
    assert level(reader, 75, 0)
    assert skip(reader).state == 0 and not save(reader, 0, 181, 0)
    assert not arm(reader, 1, 60, 0, 0)
    server.fault = "lost-skip"
    assert save(reader, 0, 1, 1)
    assert skip(reader).state == 1
    server.fault = None
    assert save(reader, 0, 1, 1)
    assert server.replayed_skip and skip(reader).revision == 1
    server.skip.update(revision=2, intro_seconds=2)
    assert not save(reader, 1, 0, 0)
    assert skip(reader).state == 2 and skip(reader).intro == 2
    assert save(reader, 2, 1, 1)
    assert server.skip["revision"] == 3 and skip(reader).state == 0
    assert play(reader, -1, 1)
    wait(lambda: audio(reader).audible > 1200)
    assert 1000 <= audio(reader).position < 2000
    assert arm(reader, 2, 1, 0, 0) and timer(reader).end == 8000
    assert arm(reader, 4, 0, 0, 0) and timer(reader).end == 16000
    assert arm(reader, 2, 1, 0, 0)
    assert control(reader, 3, 6600)
    wait(lambda: audio(reader).state == 3)
    assert audio(reader).position == 8000 and timer(reader).mode == 3
    frames = audio(reader).audible
    time.sleep(.12)
    assert audio(reader).audible == frames
    assert control(reader, 2, 0)
    wait(lambda: audio(reader).audible > frames)
    assert 9000 <= audio(reader).position < 10000
    assert control(reader, 1, 0) and control(reader, 3, 150)
    assert audio(reader).position == 150 and audio(reader).state == 3
    assert chapter(reader, 0, 1) and audio(reader).position == 1000
    captions(method, reader, control, album)
    assert arm(reader, 1, 5, 0, 5)
    assert arm(reader, 3, 30, 0, 0) and 33 <= timer(reader).seconds <= 35
    assert arm(reader, 0, 0, 0, 0) and timer(reader).mode == 0
    assert not arm(reader, 1, 21601, 0, 0)
    assert control(reader, 2, 0)
    assert arm(reader, 1, 1, 0, 1)
    start = time.monotonic()
    wait(lambda: audio(reader).state == 3)
    assert .90 <= time.monotonic() - start < 1.8 and timer(reader).mode == 3
    send = method("reader_panel", c.c_char_p, ptr, c.c_char_p, c.c_char_p, c.c_char_p, ms)
    prefs = json.loads(send(reader, b"playback.jump", b"", b"", 30))
    assert method("reader_jump_seconds", num, ptr)(reader) == 30
    latest = [v for v in prefs["rows"] if v["title"].startswith("睡前回听")]
    assert len(latest) == 1 and latest[0]["actions"][0]["action"] == "bedtime.play"
    cleared = json.loads(send(reader,b"bedtime.enable",b"",b"",0))
    assert not any(v["title"].startswith("睡前回听") for v in cleared["rows"])
    assert control(reader, 3, 6750) and control(reader, 2, 0)
    wait(lambda: audio(reader).position > 9000)
    assert not segment(reader, 7500, 8500, 2)
    assert segment(reader, 7000, 9500, 2)
    wait(lambda: repeat(reader).current == 2)
    assert 7000 <= audio(reader).position < 9500
    wait(lambda: repeat(reader).current == 0)
    assert audio(reader).position >= 9500
    assert arm(reader, 2, 1, 0, 0)
    assert control(reader, 3, 14700)
    wait(lambda: audio(reader).state == 3)
    assert timer(reader).mode == 3 and audio(reader).position == 16000
    assert not server.completed
    assert control(reader, 2, 0)
    wait(lambda: audio(reader).state == 4)
    assert control(reader, 0, 0) and timer(reader).mode == 0
    assert save(reader, 3, 0, 0)
    print("Confirmed skip retry, conflict, exact manual seek, timer priority, wall time, repeat, volume and final outro")
