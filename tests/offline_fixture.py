"""Exercise downloads with synthetic PCM and an isolated, temporary application directory."""
import ctypes as c
from pathlib import Path
from datetime import datetime, timedelta, timezone
import hashlib
import io
import json
import reading_fixture as reading
import os
import re
import sqlite3
import ssl
import struct
import subprocess
import threading
import time
import wave
import zlib


def save_previews(folder, output, names=None):
    output.mkdir(parents=True, exist_ok=True)
    for name in names or (
        "login", "download", "offline", "shelf", "player", "background", "mini", "miniline", "minitools", "minidirectory", "miniskip", "minisound",
        "minitimer", "minicount", "timer", "skip", "rate", "volume", "repeat", "captions", "home", "browse",
        "matches", "filtered", "findcompact", "authors", "works", "suggest", "nomatches",
        "turn", "discover", "catalog", "catalognight", "bindings", "voices", "tolist", "togrid", "compactcovers", "inbox", "tools", "toolslide", "toolstyle", "account", "accountnight", "points", "storage", "listen", "sound", "sounddetail",
        "playback", "playbackchoices", "transfers", "access", "appearance", "materialsample", "readingscale", "miniprefs", "mininight", "night", "compact", "recent", "shortcuts",
        "lists", "listdetail", "listmove", "listadd", "listoffline", "notequery", "notepick", "albumbookmarks",
        "sync", "notebook", "nightplayer", "chapterhover", "synopsis", "chapterlocator", "series", "narrow", "seek",
        "fine", "drag", "chapter", "rewind", "speedstep", "arrival", "directory", "nowtools", "focus",
        "focusenter", "focusreturn", "focusroll", "focuspull", "focusscrub", "focusbrowse", "focuslocator",
        "focuscompact", "focuscalm", "focuschapters", "toolsearch", "toolempty", "empty", "quick", "saved", "queuefind", "cleanup", "classic", "opaque",
    ):
        png = folder / (name + ".png")
        raw = folder / (name + ".bgra")
        if png.is_file():
            data = png.read_bytes()
        elif raw.is_file():
            header, pixels = raw.read_bytes().split(b"\n", 1)
            width, height = map(int, header.split())
            assert len(pixels) == width * height * 4
            # WinUI supplies premultiplied BGRA. A stand-alone flyout has
            # transparent corners. PNG uses straight alpha at those edges.
            rgba = bytearray(pixels)
            rgba[0::4], rgba[2::4] = pixels[2::4], pixels[0::4]
            for i, alpha in enumerate(pixels[3::4]):
                if 0 < alpha < 255:
                    for k in range(i * 4, i * 4 + 3):
                        rgba[k] = min(255, (rgba[k] * 255 + alpha // 2) // alpha)
            rows = b"".join(b"\0" + rgba[y:y + width * 4] for y in range(0, len(rgba), width * 4))

            def chunk(tag, content):
                return struct.pack(">I", len(content)) + tag + content + struct.pack(">I", zlib.crc32(tag + content))

            data = (b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", struct.pack(">2I5B", width, height, 8, 6, 0, 0, 0))
                    + chunk(b"IDAT", zlib.compress(rows)) + chunk(b"IEND", b""))
        else:
            raise AssertionError(f"Missing native window preview: {name}")
        (output / (name + ".png")).write_bytes(data)


def respond(h, path, item, media):
    state = h.server
    if path == "me/downloads/" + media.V:
        assert h.command == "DELETE"
        state.releases += 1
        return h.reply(204)
    assert h.command == "GET"
    data = state.download_data
    mime = state.codec["mime"] if state.codec else "audio/wav"
    digest = hashlib.sha256(data).hexdigest()
    etag = '"' + digest + '"'
    if path == f"items/{item}/media-versions/{media.V}/download":
        if state.fault == "denied":
            return h.reply(403, {"code": "FORBIDDEN"})
        if state.fault == "unavailable":
            return h.reply(503, {"code": "TEMPORARY_UNAVAILABLE"})
        files = [{"resource_id": t, "track_ids": [t], "url": media.MEDIA + "downloads/" + t,
                  "sha256": digest, "etag": etag, "content_type": mime, "length_bytes": len(data)}
                 for t in [media.TRACK, media.TRACK2]]
        if state.fault == "cross-origin":
            files[0]["url"] = "https://invalid.example/audio"
        expiry = datetime.now(timezone.utc) + timedelta(days=-1 if state.fault == "expired" else 7)
        return h.reply(200, {"item_id": item, "media_version_id": media.V, "timeline": media.LAYOUT,
                             "files": files, "offline_valid_until": expiry.isoformat()})
    track = path.split("/")[-1]
    assert track in [media.TRACK, media.TRACK2] and path == f"media/{media.V}/downloads/{track}"
    assert h.headers["If-Range"] == etag and h.headers["Accept-Encoding"] == "identity"
    start, end = map(int, re.fullmatch(r"bytes=(\d+)-(\d+)", h.headers["Range"]).groups())
    assert 0 <= start <= end < len(data) and end - start < 512 * 1024
    # Only the in-flight block abandoned by the network policy / restart
    # below may disconnect. Other unexpected disconnects still fail the test.
    cancellable = start == getattr(state, "cancel_offset", None)
    state.parts.append((track, start))
    time.sleep(state.chunk_delay)
    payload = data[start:end + 1]
    if state.fault == "corrupt":
        payload = bytes([payload[0] ^ 1]) + payload[1:]
    try:
        h.send_response(206)
        h.send_header("Content-Type", mime)
        h.send_header("Content-Length", str(len(payload)))
        h.send_header("ETag", etag if state.fault != "etag" else '"changed"')
        h.send_header("Content-Range", f"bytes {start}-{end}/{len(data) + (state.fault == 'range')}")
        h.end_headers()
        if getattr(state, "hold_chunk", False):
            state.hold_chunk = False
            h.wfile.write(payload[:8])
            state.chunk_started.set()
            assert state.chunk_release.wait(4), "slow download held the account mutex"
            payload = payload[8:]
        h.wfile.write(payload)
    except (BrokenPipeError, ConnectionResetError, ConnectionAbortedError, ssl.SSLEOFError):
        assert cancellable or state.fault in ("etag", "range")


def run(program, folder, server, env, item, media):
    buffer = io.BytesIO()
    with wave.open(buffer, "wb") as out:
        out.setnchannels(1)
        out.setsampwidth(2)
        out.setframerate(48000)
        out.writeframes(media.AUDIO[44:] * 2)
    server.download_data = server.codec["data"] if server.codec else buffer.getvalue()
    server.parts, server.releases = [], 0
    server.chunk_delay = .08 if program.endswith(".so") else .65
    if program.endswith(".so"):
        os.environ.update(env)
        check_api(c.CDLL(program), folder, server, item.encode(), media)
        if not server.codec and not server.assist:
            assert server.releases and server.synchronized
    else:
        env["LOCALAPPDATA" if os.name == "nt" else "HOME"] = str(folder)
        env["AUDNEXT_TEST_RENDER"] = str(folder)
        # A hosted virtual display can report reduced transparency. Exercise
        # both paths explicitly in the isolated fixture, leaving the OS alone.
        env["AUDNEXT_TEST_TRANSPARENCY"] = "1"
        try:
            subprocess.run([program, "--download-smoke"], env=env, check=True, timeout=60)
        except (subprocess.CalledProcessError, subprocess.TimeoutExpired):
            previews = [p for p in folder.iterdir() if p.suffix in (".png", ".bgra")]
            print("Completed synthetic window scenes:", [p.stem for p in sorted(previews, key=lambda p: p.stat().st_mtime)])
            raise
        finally:
            print("Test login, file ranges, sessions, closes, sign-outs:",
                  server.logins, len(server.parts), server.starts, server.closes, server.logouts, flush=True)
        assert server.logins == server.logouts == server.starts == server.closes == 1
        assert len(list(folder.rglob("*.audio"))) == 2
        # Populate only the isolated smoke profile. The completed book above
        # is the sole playable edition. These unfinished jobs deliberately
        # have no details, audio, manifests or permissions.
        database, = folder.glob("**/Audnext/Desktop/progress/*.sqlite3")
        with sqlite3.connect(database) as db:
            assert db.execute("SELECT count(*) FROM downloads WHERE state=4").fetchone() == (1,)
            for i, (title, state, received, problem) in enumerate([
                ("山海之间", 3, 183, ""),
                ("暮色电台 · 在海边遇见的陌生人", 5, 77, "网络连接中断"),
                ("长街旧事", 6, 0, "请联网重新验证"),
            ], start=1):
                db.execute("""INSERT INTO downloads(rowid,item,version,title,credits,detail,cover,state,queued,bytes,total,done,count,message)
                    VALUES(?,?,?,?,'','',?,?,1,?,?,?,24,?)""",
                    (-i, f"bbbbbbbb-bbbb-4bbb-bbbb-{i:012d}", media.V, title, media.png(i+1), state,
                     received*1024*1024, 268*1024*1024, received//12, problem))
        db.close()
        before = server.requests
        try:
            subprocess.run([program, "--offline-smoke"], env=env, check=True, timeout=60)
        except (subprocess.CalledProcessError, subprocess.TimeoutExpired):
            trace = folder / "steps.txt"
            if trace.is_file():
                steps = list(dict.fromkeys(trace.read_text().splitlines()))
                print("Offline steps (step, action, state, position, search):", steps[:20], steps[-10:])
            raise
        assert server.requests == before, "offline UI made a network request"
        assert not server.ranges and not server.seeks
        save_previews(folder, Path("build/previews"))
        if os.name == "nt":
            save_previews(folder, Path("build/previews"), ["chaptergroups", "chaptergroupsnight"])
        print("Window download, offline search return, inline playback, skip, sleep timer, focus and mini playback passed")
    assert not server.failed and (server.parts or server.assist) and 480 in server.images


def check_api(lib, folder, server, item, media):
    ptr, text, num, ms = c.c_void_p, c.c_char_p, c.c_int32, c.c_int64

    def method(name, result, *args):
        func = getattr(lib, "aud_" + name)
        func.restype, func.argtypes = result, args
        return func

    class Status(c.Structure):
        _fields_ = [("state", num), ("position", ms), ("duration", ms), ("audible", c.c_uint64)]

    class TimerOptions(c.Structure):
        _fields_ = [("minutes", c.c_uint32), ("chapters", c.c_uint32), ("night", c.c_uint32)]

    class Transfer(c.Structure):
        _fields_ = [("state", num), ("allowed", num), ("bytes", ms), ("total", ms),
                    ("done", num), ("count", num), ("until", ms), ("local", num), ("pending", num)]

    new = method("reader_new", ptr)
    client = new()
    page = method("reader_page", ptr, ptr, num, text, num)
    free = method("reader_free", None, ptr)
    offline = method("reader_offline", num, ptr)
    logout = method("reader_logout", num, ptr)
    download = method("reader_download", num, ptr, num)
    info = method("reader_download_state", Transfer, ptr)
    progress = method("reader_progress", media.Progress, ptr, num)
    play = method("reader_play", num, ptr, ms, num)
    control = method("reader_control", num, ptr, num, ms)
    start_row = method("reader_play_shelf", ptr, ptr, text, num)
    seek_chapter = method("reader_seek_playing_chapter", num, ptr, text, num)
    audio = method("reader_status", Status, ptr)
    options = method("reader_timer_options", TimerOptions, ptr)
    arm = method("reader_set_sleep", num, ptr, num, num, num, num)
    display = method("reader_remember_display", num, ptr, num, num)
    error = method("reader_error", text, ptr)

    def restart():
        nonlocal client
        free(client)
        client = new()

    def wait(condition):
        for _ in range(400):
            if condition():
                return
            time.sleep(.02)
        raise AssertionError((error(client), info(client).state))

    def read(section, query=""):
        p = page(client, section, query.encode(), 0)
        assert p, error(client)
        key = method("page_item_id", text, ptr, num)(p, 0)
        method("page_free", None, ptr)(p)
        return key

    def login(user=b"fixture-reader"):
        assert method("reader_login", num, ptr, text, text, text)(
            client, server.origin.encode(), user, b"fixture-password"), error(client)
        assert read(0)

    def select(local=True, preferred=False):
        assert read(3 if local else 2) == item
        a = method("reader_album", ptr, ptr, text)(client, item)
        assert a and method("album_count", num, ptr)(a) == 2
        a = media.wait_for_jacket(method, client, a)
        assert method("album_cover", ptr, ptr)(a)
        context = method("album_text", text, ptr, num)(a, 4)
        method("album_free", None, ptr)(a)
        assert info(client).local == (local or preferred)
        return context

    def finish(state=4):
        wait(lambda: info(client).state > 2)
        value = info(client)
        assert value.state == state and not value.pending, (state, value.state, error(client))
        if state == 4:
            assert value.bytes == value.total == 2 * len(server.download_data) and value.done == value.count == 2

    try:
        assert not offline(client)
        if server.assist:
            from assist_fixture import check
            login()
            context = select(False)
            check(method, client, server, wait, play, audio, control, context)
            wait(lambda: progress(client, 1).state == 0 and server.completed)
            events = server.synchronized
            assert server.starts == server.closes == 1 and any(e["action"] == "pause" for e in events)
            assert {8000,9000,16000}.issubset({e["position"]["book_ms"] for e in events if e["action"]=="seek"})
            for e in events:
                if e["action"] == "listen":
                    span=e["position"]["book_ms"] - e["interval_start"]["book_ms"]
                    assert abs(span - e["listened_ms"]) < 20, "skipped audio counted as listening"
            assert logout(client)
            return
        if server.codec:
            login()
            select(False)
            assert download(client, 1)
            finish()
            restart()
            before = server.requests
            assert offline(client)
            select()
            assert method("reader_speed", num, ptr, num)(client, 175)
            assert play(client, 7400, 1)
            wait(lambda: audio(client).position > 8300 or audio(client).state < 0)
            assert audio(client).audible and audio(client).state == 2, error(client)
            assert control(client, 3, 12000)
            wait(lambda: audio(client).position > 12300)
            assert control(client, 0, 0)
            assert before == server.requests and server.ranges == 0
            print("Verified local playback, variable speed, track transition and seek", server.codec["mime"])
            return
        send_panel = method("reader_panel", text, ptr, text, text, text, ms)
        def panel(op, key="", arg=0, value=""):
            data = send_panel(client, op.encode(), key.encode(), value.encode(), arg)
            assert data, (op, error(client))
            return json.loads(data)
        length = method("reading_length", num, text, c.c_uint32)
        assert length("  书单🎧  ".encode(), 1) == 3
        assert length("一\n二".encode(), 1) == -1 and length("一\n二".encode(), 0) == 3
        server.fault = "disabled"
        login()
        select(False)
        assert not info(client).allowed and not download(client, 1)
        legacy = panel("list.prepare", item.decode() + "/" + media.V)
        assert len(legacy["rows"]) == 1
        append = legacy["rows"][0]["actions"][0]
        assert append["action"] == "list.append"
        assert len(panel("list.append", append["key"])["rows"]) == 1
        print("Verified adding a whole book to an older site without track support")
        assert logout(client)
        server.fault = None
        login()
        select(False)
        assert info(client).allowed and info(client).state == 0
        # Pause after receiving headers and eight bytes. Removal must wait for
        # the reader to close the partial file, never for the rest of the GET.
        server.chunk_started = threading.Event()
        server.chunk_release = threading.Event()
        server.hold_chunk = True
        server.cancel_offset = 0
        assert download(client, 1) and server.chunk_started.wait(4)
        try:
            assert download(client, 2) and info(client).state == 3
            assert download(client, 3), error(client)
            assert info(client).state == 0 and not list(folder.rglob("*.part"))
        finally:
            server.chunk_release.set()
            del server.cancel_offset
        print("Paused a held response body and removed its partial file before release")
        for fault in ["cross-origin", "expired", "etag", "range", "corrupt"]:
            server.fault = fault
            assert download(client, 1)
            finish(5)
            assert not list(folder.rglob("*.audio"))
        server.fault = None
        reading.check(panel, send_panel, client, server, item.decode() + "/" + media.V)
        cost = method("network_cost", None, num)
        cost(2)
        assert panel("transfers.network", "unmetered")
        parts = len(server.parts)
        assert download(client, 1)
        time.sleep(.14)
        assert len(server.parts) == parts and info(client).state == 1
        assert "等待非计费网络" in panel("transfers")["rows"][0]["info"]
        server.chunk_started = threading.Event()
        server.chunk_release = threading.Event()
        server.hold_chunk = True
        server.cancel_offset = 128 * 1024
        cost(1)
        assert server.chunk_started.wait(4)
        try:
            started = time.monotonic()
            assert panel("account")["rows"][0]["title"] == "示例读者"
            elapsed = time.monotonic() - started
            assert elapsed < 2.5
            print(f"Account and portrait loaded in {elapsed:.2f} s with a download block stalled")
        finally:
            server.chunk_release.set()
        wait(lambda: info(client).bytes == 128 * 1024)
        cost(2)
        wait(lambda: info(client).state == 1)
        assert info(client).bytes == 128 * 1024
        before = server.requests
        queued = panel("transfers.monitor")
        assert queued["transfers"]["pending"] == 1 and queued["rows"][0]["meter"]["state"] == 1
        assert 0 < queued["rows"][0]["meter"]["fraction"] < 10000 and server.requests == before
        assert panel("transfers.pause_all")["rows"]
        cost(1)
        time.sleep(.12)
        assert info(client).state == 3
        assert any("已暂停" in v["info"] for v in panel("transfers", arg=1)["rows"])
        paused = panel("transfers.monitor", arg=1)
        assert paused["transfers"]["paused"] == 1 and paused["transfers"]["pending"] == 0
        assert paused["rows"][0]["meter"]["fraction"] == queued["rows"][0]["meter"]["fraction"]
        assert panel("transfers.resume_all")["rows"]
        # Quitting the application during a resumed transfer must also preserve the partial.
        restart()
        assert offline(client)
        select()
        assert info(client).state == 3 and not play(client, 0, 1) and not download(client, 1)
        assert info(client).bytes == 128 * 1024
        del server.cancel_offset
        restart()
        login()
        select()
        server.parts.clear()
        assert download(client, 1)
        finish()
        assert server.parts[0] == (media.TRACK, 128 * 1024)
        assert "仅非计费网络下载" in panel("transfers")["note"]
        assert panel("transfers.network", "any")
        cost(0)
        assert not list(folder.rglob("*.part"))
        assert "可离线收听 1 / 1" in panel("storage")["rows"][0]["info"]
        first = panel("transfers", arg=3)["rows"][0]
        assert first["meter"] == {"state": 4, "fraction": 10000}
        assert first["transfer"]["listened"] <= 0 and first["transfer"]["label"] == "可离线收听"
        assert first["actions"][0]["action"] == "transfers.play"
        assert first["actions"][-1]["confirm"] and first["actions"][-1]["action"] == "transfers.remove"
        assert not send_panel(client, b"transfers.play", (first["key"].split("/")[0] + "/00000000-0000-0000-0000-000000000000").encode(), b"", 0)
        cover = method("reader_transfer_cover", ptr, ptr, text)(client, first["key"].encode())
        assert cover
        method("image_free", None, ptr)(cover)
        renewal = next(a for a in first["actions"] if a["action"] == "transfers.renew")
        blocks = len(server.parts)
        assert panel("transfers.renew", renewal["key"])["rows"] and len(server.parts) == blocks
        def batch_step(view, op, row=None):
            source = view if row is None else view["rows"][row]
            command = next(a for a in source["actions"] if a["action"] == "batch." + op)
            return panel(command["action"], command["key"], command["arg"])

        chosen = batch_step(panel("batch.renew"), "pick")
        planned = batch_step(chosen, "review")
        assert "许可" in next(c for c in planned["actions"] if c["action"] == "batch.start")["confirm"]
        started = batch_step(planned, "start")
        assert started["navigate"] == "batch"
        assert "已更新 1 本许可" in panel("batch.next", started["next"])["note"]
        assert server.parts and len(server.parts) == blocks
        assert not send_panel(client, b"batch.next", started["next"].encode(), b"", 0)
        assert read(3) == item
        assert info(client).count == info(client).done == 1
        assert info(client).bytes == 2 * len(server.download_data)
        select(False)
        assert not info(client).local and download(client, 4) and info(client).local
        assert play(client, 0, 1)
        wait(lambda: audio(client).audible > 0)
        assert control(client, 0, 0)
        wait(lambda: progress(client, 1).state == 0)
        assert server.ranges == 0
        restart()
        database = next(folder.glob("Audnext/Desktop/progress/*.sqlite3"))
        with sqlite3.connect(database) as db:
            for i in range(17):
                db.execute("INSERT INTO downloads(item,version,title,credits,detail,state,queued) VALUES (?,?,?,'','',3,1)",
                           (f"bbbbbbbb-bbbb-4bbb-bbbb-{i:012d}", "00000000-0000-0000-0000-000000000000", f"已暂停 {i}"))
        db.close()
        before = server.requests
        assert offline(client)
        # Inspect sorting, filters, page keys, local author search and permissions
        # on the same 18 tasks used by the removal fixture below.
        downloads = panel("transfers", value="已暂停")
        assert downloads["transfers"]["count"] == 18 and downloads["transfers"]["paused"] == 17
        assert downloads["transfers"]["offline"] and len(downloads["rows"]) == 16
        assert not any(a["action"] in ("transfers.network", "batch.renew") for a in downloads["actions"])
        def follow(view, label):
            cmd = next(a for a in view["actions"] if a["label"] == label)
            return panel(cmd["action"], cmd["key"], cmd["arg"], cmd["value"])
        ordered = follow(downloads, "书名")
        assert ordered["rows"][2]["title"] == "已暂停 2"
        last = follow(ordered, "下一页")
        assert last["rows"][0]["title"] == "已暂停 16"
        assert last["transfers"]["query"] == "已暂停"
        ready = follow(follow(last, "清除搜索"), "可收听")
        assert len(ready["rows"]) == 1 and ready["rows"][0]["key"] == first["key"]
        assert any(a["label"] == "书名" and a["tone"] == "activeSort" for a in ready["actions"])
        assert not panel("transfers", value="无匹配下载")["rows"][0]["key"]
        assert server.requests == before
        view = panel("batch.remove")
        assert "已选 0 本" in view["note"] and len(view["rows"]) == 16
        view = batch_step(view, "page")
        view = batch_step(view, "pick")
        view = batch_step(view, "review")
        assert len(view["rows"]) == 2
        started = batch_step(view, "start")
        assert "剩余 2 本" in panel("batch.stop", started["next"])["note"]
        view = batch_step(batch_step(panel("batch.remove"), "page"), "pick")
        started = batch_step(batch_step(view, "review"), "start")
        progress_view = panel("batch.next", started["next"])
        assert progress_view["navigate"] == "batch" and progress_view["value"] == 5000
        summary = panel("batch.next", progress_view["next"])
        assert "已移除 2 本" in summary["note"]
        chosen = batch_step(panel("batch.remove"), "pick")
        assert "已暂停" not in chosen["rows"][0]["title"]
        remaining = batch_step(chosen, "toggle", 0)
        started = batch_step(batch_step(remaining, "review"), "start")
        while started["navigate"] == "batch":
            started = panel("batch.next", started["next"])
        assert "已移除 15 本" in started["note"] and len(panel("batch.remove")["rows"]) == 1
        print("Verified batch license refresh, paging, cancellation and selected offline removal")
        assert not page(client, 2, b"", 0)
        assert not read(3, "missing") and read(3, "林舟") == item
        assert read(3, "闻溪") == item
        browse = method("reader_browse", ptr, ptr, num, text, num, num)
        def local_view(options):
            page = browse(client, 3, b"", 0, options)
            assert page, error(client)
            try:
                return (method("page_len", num, ptr)(page), method("page_order", num, ptr)(page),
                        method("page_progress", num, ptr, num)(page, 0))
            finally:
                method("page_free", None, ptr)(page)
        assert local_view(64 | 128)[1] == 4
        assert not start_row(client, b"bbbbbbbb-bbbb-4bbb-bbbb-000000000000", 1)
        playing = start_row(client, item, 1)
        assert playing and not method("reader_is_current", num, ptr)(client)
        now_key = method("album_text", text, ptr, num)(playing, 4)
        method("album_free", None, ptr)(playing)
        wait(lambda: audio(client).audible > 0)
        assert control(client, 1, 0) and control(client, 3, 4500)
        wait(lambda: audio(client).position == 4500)
        listening = panel("transfers")["rows"][0]
        assert [c["action"] for c in listening["actions"]] == ["transfers.play"]
        assert panel("transfers.play", listening["key"])["navigate"] == "playing"
        assert audio(client).state == 3 and audio(client).position == 4500
        assert read(3) == item
        assert not seek_chapter(client, now_key + b"-stale", 1)
        assert not seek_chapter(client, now_key, 2) and audio(client).position == 4500
        assert seek_chapter(client, now_key, 1)
        wait(lambda: 8000 <= audio(client).position < 9001)
        assert audio(client).state == 3 and not method("reader_is_current", num, ptr)(client)
        assert control(client, 3, 4500)
        wait(lambda: audio(client).position == 4500)
        assert not read(3, "missing") and not start_row(client, item, 1)
        assert audio(client).state == 3 and audio(client).position == 4500
        assert read(3, "林舟") == item
        replay = start_row(client, item, 1)
        assert replay
        method("album_free", None, ptr)(replay)
        wait(lambda: 4500 < audio(client).position < 6000)
        grouped = panel("lists")
        valid = next(r for r in grouped["rows"] if r["key"] == reading.SERIES)
        start = next(c for c in valid["actions"] if c["action"] == "list.play")
        assert panel(start["action"], start["key"])["navigate"] == "playing"
        wait(lambda: audio(client).audible > 0)
        assert len(panel("order.current")["rows"]) == 1
        assert audio(client).position < 8000
        assert control(client, 0, 0) and server.requests == before
        print("Verified local queue playback of a remapped track and exclusion of the expired episode")
        print("Offline one-click play and resume stayed on the shelf and rejected stale rows")
        select()
        # A stale row must never be applied to a new sort order or a changed note.
        def notebook_action(view, action, value="", row=None):
            source = view if row is None else view["rows"][row]
            cmd = next(a for a in source["actions"] if a["action"] == "notebook." + action)
            return panel(cmd["action"], cmd["key"], cmd["arg"], value)

        token = item.decode() + "/" + media.V
        for i in range(25):
            panel("marks.add", token, i * 500, "片段 " + str(i))
        marks = panel("marks")
        assert [r["at"] for r in marks["rows"]] == [n*500 for n in range(25)]
        assert marks["rows"][4]["paper"]["progress"] == 1250
        pending = next(c for c in marks["actions"] if c["action"] == "marks.filter" and c["arg"] == 1)
        matches = panel("marks.filter", pending["key"], pending["arg"], "片段 12")
        assert len(matches["rows"]) == 1 and matches["rows"][0]["at"] == 6000
        copy = next(c for c in matches["rows"][0]["actions"] if c["action"] == "marks.copy")
        assert panel("marks.copy", copy["key"])["note"] == "片段 12"
        visit = method("reader_visit_panel", text, ptr, text, text, text, ms, ms)
        def show(op, view=None, arg=0, query="", offset=0):
            ticket = b"" if view is None else view["actions"][0]["key"].encode()
            raw = visit(client, op.encode(), ticket, query.encode(), arg, offset)
            assert raw, (op, error(client))
            return json.loads(raw)
        root = show("notebook", offset=-1)
        recent = show("notebook.search", root, query="片段")
        filtered = show("notebook.status", recent, arg=1)
        grouped = show("notebook.group", filtered)
        scoped = show("notebook.book", grouped)
        last = show("notebook.page", scoped, arg=1)
        assert len(last["rows"]) == 1 and last["rows"][0]["detail"] == "片段 24"
        books = show("notebook.books", last, offset=83)
        assert books["reading"]["kind"] == "books"
        returned = show("panel.back")
        assert returned["reading"] == last["reading"] and returned["offset"] == 83
        assert returned["rows"][0]["detail"] == "片段 24"
        assert not send_panel(client, b"notebook.delete", last["actions"][0]["key"].encode(), b"", 0)
        view = panel("notebook")
        by_book = notebook_action(view, "books")
        assert len(by_book["rows"]) == 1 and "25 条书签" in by_book["rows"][0]["info"]
        by_book = notebook_action(by_book, "books.search", "森林")
        scoped = notebook_action(by_book, "books.pick", row=0)
        assert scoped["reading"]["caption"] == "森林来信"
        assert notebook_action(scoped, "copy", row=0)["navigate"] == "copy"
        view = notebook_action(scoped, "all")
        assert len(view["rows"]) == 24
        old = view["actions"][0]["key"].encode()
        view = notebook_action(view, "group")
        assert not send_panel(client, b"notebook.delete", old, b"", 0)
        assert "00:00:00" in view["rows"][0]["info"]
        view = notebook_action(view, "select")
        view = notebook_action(view, "toggle", row=5)
        view = notebook_action(view, "page")
        view = notebook_action(view, "pick")
        assert "已选 2 条" in view["note"]
        saved = notebook_action(view, "export")
        target = folder / "picked.txt"
        panel("export.save", saved["next"], value=str(target.resolve()))
        content = target.read_text(encoding="utf8")
        assert "片段 5\n" in content and "片段 24\n" in content and "片段 9\n" not in content
        view = notebook_action(view, "cancel")
        assert len(view["rows"]) == 1 and view["rows"][0]["detail"] == "片段 24"
        view = notebook_action(view, "edit", "笔记 AbC\n第二行", 0)
        view = notebook_action(view, "pending")
        view = notebook_action(view, "book", row=0)
        view = notebook_action(view, "search", "abc")
        assert len(view["rows"]) == 1 and view["rows"][0]["title"] != "未记录书名"
        saved = notebook_action(view, "export")
        target = folder / "selected.txt"
        panel("export.save", saved["next"], value=str(target.resolve()))
        contents = target.read_text(encoding="utf8")
        assert "笔记 AbC\n第二行" in contents and "片段 2" not in contents
        assert notebook_action(view, "open", row=0)["navigate"] == "detail"
        reopened = method("reader_album", ptr, ptr, text)(client, item)
        assert reopened and info(client).local
        method("album_free", None, ptr)(reopened)
        assert play(client, 3000, 1)
        wait(lambda: audio(client).audible > 0)
        assert notebook_action(view, "play", row=0)["navigate"] == "playing"
        wait(lambda: audio(client).position >= 12000)
        assert control(client, 1, 0)
        assert options(client).minutes == 30 and options(client).night == 0
        assert arm(client, 1, 37 * 60, 0, 0)
        assert arm(client, 3, 15 * 60, 0, 0)
        assert arm(client, 2, 2, 0, 0) and arm(client, 0, 0, 0, 0)
        assert not arm(client, 2, 1000, 0, 0)
        assert display(client, 2, 1) and not display(client, 2, 2)
        class BookmarkTimes(c.Structure):
            _fields_ = [("times", c.POINTER(ms)), ("count", c.c_uint32)]

        bookmarks = method("reader_bookmark_times", BookmarkTimes, ptr)
        pins = bookmarks(client)
        assert pins.times[:pins.count] == list(range(0, 12001, 500))
        assert not send_panel(client, b"instant.add", b"old", b"", 12000)
        assert panel("instant.add", token, 12000)["navigate"] == "marked"
        assert "已有" in panel("instant.add", token, 12000)["note"]
        assert bookmarks(client).count == 25  # two notes at the same time
        assert control(client, 0, 0)
        assert bookmarks(client).count == 0
        view = notebook_action(view, "reset")
        for _ in range(26):
            view = notebook_action(view, "delete", row=0)
        assert not view["rows"] and server.requests == before
        print("Verified offline notebook paging, stale actions, editing, selection export and replay")
        from assist_fixture import Rule
        skip = method("reader_skip", Rule, ptr)
        save = method("reader_set_skip", num, ptr, ms, num, num)
        assert skip(client).state == 0 and save(client, 0, 1, 1)
        assert skip(client).state == 1 and server.skip["revision"] == 0
        class ListeningTools(c.Structure):
            _fields_ = [("effect", text), ("fast", num), ("intro", c.c_uint32), ("outro", c.c_uint32)]

        indicators = method("reader_listening_tools", ListeningTools, ptr)
        # Before playback the selected book has a rule but the dock has none.
        assert not indicators(client).intro and not indicators(client).effect
        panel("sound.select", "clear")
        panel("sound.fast", arg=1)
        tools = indicators(client)
        assert tools.effect.decode() == "清澈人声" and tools.fast
        panel("sound.select", "original")
        assert not indicators(client).effect and indicators(client).fast
        panel("sound.fast", arg=0)
        assert not indicators(client).fast and server.requests == before
        assert method("reader_speed", num, ptr, num)(client, 150)
        assert play(client, 7600, 1)
        assert (indicators(client).intro, indicators(client).outro) == (1, 1)
        # Explicit seek inside the outro stays exact. Natural transition still
        # skips the following intro, even with playback speed above 1x.
        wait(lambda: audio(client).position > 9000)
        frames = audio(client).audible
        assert not read(3, "missing")
        wait(lambda: audio(client).audible > frames)
        restored = method("reader_reopen", ptr, ptr)(client)
        assert restored and info(client).local and method("reader_is_current", num, ptr)(client)
        method("album_free", None, ptr)(restored)
        assert control(client, 1, 0)
        pos = audio(client).position
        assert audio(client).audible > 0 and control(client, 0, 0)
        assert not indicators(client).intro and not indicators(client).outro
        restart()
        assert options(client).night == 0
        assert offline(client)
        saved_timer = options(client)
        assert (saved_timer.minutes, saved_timer.chapters, saved_timer.night) == (37, 2, 1)
        assert display(client, 2, 0)
        select()
        count, order, played = local_view(5)
        assert count == 1 and order == 4 and 5000 < played < 10000
        assert local_view(6)[0] == 0 and local_view(7)[0] == 0
        select()
        assert skip(client).state == 1 and (skip(client).intro, skip(client).outro) == (1, 1)
        assert progress(client, 0).speed == 150
        assert play(client, -1, 1)
        wait(lambda: audio(client).audible > 500)
        assert pos <= audio(client).position < pos + 1000
        assert control(client, 0, 0)
        restart()
        assert server.requests == before
        login()
        wait(lambda: server.synchronized and progress(client, 1).state == 0)
        assert server.synchronized[-1]["position"]["book_ms"] >= pos
        wait(lambda: server.skip["revision"] == 1)
        select()
        assert skip(client).state == 0 and skip(client).revision == 1
        restart()
        before = server.requests
        assert offline(client)
        select()
        assert save(client, 1, 3, 0)
        restart()
        assert server.requests == before
        # Another client updated the same rule while this one was offline.
        server.skip.update(revision=2, intro_seconds=0, outro_seconds=2)
        login()
        select()
        assert skip(client).state == 2 and skip(client).outro == 2 and skip(client).intro == 0
        assert not save(client, 1, 3, 0) and server.skip["revision"] == 2
        assert save(client, 2, 0, 0) and skip(client).state == 0
        print("Verified offline skip, restart, background sync and stale revision protection")
        server.fault = "unavailable"
        assert play(client, 0, 1)
        wait(lambda: audio(client).audible > 0)
        assert control(client, 0, 0)
        wait(lambda: progress(client, 1).state == 0)
        server.fault = "moved"
        server.base += 1
        sessions = server.starts
        assert play(client, -1, 1)
        wait(lambda: audio(client).audible > 0)
        assert 2600 <= audio(client).position < 3600 and server.starts == sessions + 1
        assert control(client, 0, 0)
        wait(lambda: progress(client, 1).state == 0)
        server.fault = "denied"
        assert not play(client, 0, 1) and info(client).state == 6
        restart()
        assert offline(client)
        select()
        assert not play(client, 0, 1)
        restart()
        server.fault = None
        login()
        select()
        assert download(client, 1)
        finish()
        restart()
        target = next(folder.rglob(media.TRACK + ".audio"))
        target.write_bytes(bytes([0]) + server.download_data[1:])
        assert offline(client)
        select()
        assert play(client, 0, 1)
        wait(lambda: audio(client).state < 0)
        assert not audio(client).audible and info(client).state == 5
        restart()
        login()
        select()
        assert download(client, 1)
        finish()
        assert target.read_bytes() == server.download_data
        restart()
        # A sync deadline must never extend or shorten the media grant.
        with sqlite3.connect(next(folder.glob("Audnext/Desktop/progress/*.sqlite3"))) as db:
            db.execute("UPDATE downloads SET lease=json_set(lease,'$.sync_deadline_at','2000-01-01T00:00:00Z')")
            previous = db.execute("SELECT count(*) FROM events").fetchone()
        # This process loads both Python SQLite and the Rust library's
        # bundled SQLite. Close the fixture writer before restarting the app.
        db.close()
        assert offline(client)
        select()
        assert info(client).state == 4
        assert "进度仅保存在本机" in method("reader_download_text", text, ptr)(client).decode()
        assert play(client, 4000, 1)
        wait(lambda: audio(client).audible > 0)
        last_output = audio(client)
        assert control(client, 0, 0)
        restart()
        with sqlite3.connect(database) as db:
            assert previous == db.execute("SELECT count(*) FROM events").fetchone()
            saved, = db.execute("SELECT position FROM downloads").fetchone()
        assert 4000 <= saved < 5000, (saved, last_output.position, last_output.audible)
        db.close()
        login()
        select()
        assert play(client, -1, 1)
        wait(lambda: audio(client).audible > 0)
        assert 4000 <= audio(client).position < 5500
        assert control(client, 0, 0)
        wait(lambda: progress(client, 1).state == 0)
        restart()
        with sqlite3.connect(next(folder.glob("Audnext/Desktop/progress/*.sqlite3"))) as db:
            db.execute("UPDATE downloads SET until=1")
        db.close()
        assert offline(client)
        select()
        assert info(client).state == 7 and not play(client, 0, 1)
        expired = panel("transfers", arg=2)["rows"][0]
        assert expired["transfer"]["warning"] and not any(c["action"] == "transfers.play" for c in expired["actions"])
        assert not method("reader_transfer_cover", ptr, ptr, text)(client, expired["key"].encode())
        assert not send_panel(client, b"transfers.play", expired["key"].encode(), b"", 0)
        line = method("reader_download_line", text, ptr, num)
        assert info(client).state == 7 and "过期" in line(client, 0).decode()
        assert not download(client, 6)
        restart()
        login()
        select()
        chunks = len(server.parts)
        assert download(client, 6) and info(client).state == 4
        assert len(server.parts) == chunks and "本机播放" in line(client, 0).decode()
        assert "许可" in line(client, 1).decode() and line(client, 2) is None
        finish()
        select(False)
        switched = method("reader_substituted", num, ptr)
        assert not switched(client)
        streamable = method("reader_can_stream", num, ptr)
        assert panel("playback.local", arg=1)
        select(False, preferred=True)
        assert streamable(client) and download(client, 5) and not info(client).local
        assert download(client, 4) and info(client).local
        select()
        assert not streamable(client) and not download(client, 5)
        assert panel("playback.local", arg=0)
        select(False)
        assert panel("playback.fallback", arg=1)
        for mode, fault, hint in [(1, "no-original", "无法直放"), (2, "hls-busy", "播放名额")]:
            assert panel("playback.mode", arg=mode)
            server.fault = fault
            assert play(client, 4200, 1)
            wait(lambda: audio(client).state < 0)
            assert hint in error(client).decode() and not switched(client)
            assert control(client, 0, 0)
        assert panel("playback.mode", arg=0)
        server.fault = "cannot-start"
        assert play(client, 4200, 1)
        wait(lambda: audio(client).audible > 0 or audio(client).state < 0)
        assert switched(client) and info(client).local and audio(client).position >= 4200
        assert control(client, 0, 0)
        wait(lambda: progress(client, 1).state == 0)
        select(False)
        server.fault = "playback-full"
        assert play(client, 4200, 1)
        wait(lambda: audio(client).state < 0)
        assert not switched(client) and not audio(client).audible
        server.fault = None
        restart()
        login()
        assert logout(client) and not offline(client)
        login(b"other-profile")
        assert not read(3) and progress(client, 1).speed == 100
        assert not method("reader_album", ptr, ptr, text)(client, item)
        restart()
        assert not offline(client)
        send_panel = method("reader_panel", text, ptr, text, text, text, ms)
        def panel(op, key="", arg=0, value=""):
            data = send_panel(client, op.encode(), key.encode(), value.encode(), arg)
            assert data, (op, error(client))
            return json.loads(data)
        length = method("reading_length", num, text, c.c_uint32)
        assert length("  书单🎧  ".encode(), 1) == 3
        assert length("一\n二".encode(), 1) == -1 and length("一\n二".encode(), 0) == 3
        server.fault = "disabled"
        login()
        select()
        assert info(client).state == 6 and not info(client).allowed
        assert not play(client, 0, 1) and not download(client, 1)
        assert logout(client)
        server.fault = None
        login()
        select()
        assert info(client).allowed and download(client, 1)
        finish()
        view = batch_step(panel("batch.remove"), "pick")
        started = batch_step(batch_step(view, "review"), "start")
        wait(lambda: download(client, 3))
        stale = panel("batch.next", started["next"])
        assert "1 本未完成" in stale["note"] and "已变化" in stale["rows"][0]["info"]
        assert not read(3) and not list(folder.rglob("*.audio"))
        assert logout(client)
        print("Validated ranges, resume, restart, offline progress, grant expiry, denial, repair, logout and removal")
    finally:
        free(client)
