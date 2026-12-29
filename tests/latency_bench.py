"""Measure real reader calls with a synthetic account, HTTPS and a silent PCM sink."""
import argparse
import ctypes as c
import json
import os
import ssl
from pathlib import Path
from statistics import median
import tempfile
import subprocess
import time
import threading
from urllib.parse import urlsplit

import media_fixture as media
import site_smoke as site


class TimedSite(site.Fixture):
    def auth(self, rotated):
        # These measurements start with a fresh, working access cookie.
        self.server.expired = True
        super().auth(rotated)

    def serve(self):
        state = self.server
        path = urlsplit(self.path).path.removeprefix("/api/v1/")
        start = time.perf_counter()
        if span := self.headers.get("Range"):
            a, b = map(int, span.removeprefix("bytes=").split("-"))
            state.ranges_seen.append((a, b))
        state.log.append((start, path))
        time.sleep(state.delay)
        try:
            super().serve()
        except (BrokenPipeError, ConnectionResetError, ssl.SSLEOFError):
            # Seeking or stopping deliberately interrupts any outstanding read-ahead.
            if not span and "/segments/" not in path and "/covers/" not in path:
                raise
            self.close_connection = True


class CheckingSite(TimedSite):
    """Check overlap by ordering events instead of relying on wall-clock cutoffs."""

    def serve(self):
        path = urlsplit(self.path).path.removeprefix("/api/v1/")
        state = self.server
        if path in ("me/continue", "me/library-home"):
            if self.headers["Cookie"] == site.ACCESS + "a" * 43:
                # Both requests reached the server with the original cookie.
                # Late rejection of either one must share the same refresh.
                state.home_pair.wait()
                return self.reply(401, {"code": "UNAUTHORIZED"})
            if state.home_error and path == "me/library-home":
                assert self.headers["Cookie"] == state.current_access
                return self.reply(state.home_error, {"code": "NOT_FOUND" if state.home_error == 404 else "FORBIDDEN"})
        if path == "me/notifications/summary":
            assert self.headers["Cookie"] == state.current_access
            assert not state.badge_started.is_set(), "duplicate notification request"
            state.badge_started.set()
            if state.no_inbox:
                return self.reply(404, {"code": "NOT_FOUND"})
            if state.block_until_logout:
                assert state.logging_out.wait(5), "unread count blocked logout"
                self.close_connection = True
                return
            assert state.output_started.wait(10), "unread count blocked browsing or playback"
        if path == "auth/logout":
            state.logging_out.set()
        if path == "me/track-favorites/" + site.ITEM:
            assert self.headers["Cookie"] == state.current_access and self.command == "GET"
            if not state.favorites_started.is_set():
                state.favorites_started.set()
                assert state.audio_started.wait(5), "waiting for a heart icon blocked playback"
                # A panel edit replaces this pending lookup. The original
                # response must not become the current track's state.
                assert state.favorites_reloaded.wait(6)
                self.close_connection = True
                return
            assert state.removed and not state.favorites_reloaded.is_set()
            state.favorites_reloaded.set()
        if path == f"me/track-favorites/{site.ITEM}/{media.TRACK}":
            assert self.command == "DELETE" and self.headers.get("Origin") == state.origin
            assert self.headers["Cookie"] == state.current_access and not state.removed
            state.removed = True
            return self.reply(204)
        if path == "me/track-favorites":
            assert self.command == "GET" and self.headers["Cookie"] == state.current_access and state.removed
            return self.reply(200, {"items": [], "next_cursor": None})
        if "/tracks/" in path or "/manifests/" in path or "/artifacts/" in path:
            state.audio_started.set()
        if state.deny_cover and path == "items/" + site.ITEM:
            assert self.headers["Cookie"] == state.current_access
            return self.reply(200, state.confirmed_item)
        if path.endswith("/covers/" + media.COVER + "/480") and state.replaced:
            # The stale card's representation must not have been committed.
            assert "If-None-Match" not in self.headers
            assert self.headers["Cookie"] == state.current_access
            if state.deny_cover:
                # A stall after 403 headers must never look like a slow image.
                self.send_response(403)
                self.send_header("Content-Length", "200")
                self.end_headers()
                self.wfile.write(b'{"code":')
                assert state.logging_out.wait(5)
                self.close_connection = True
                return
            state.large_cover.set()
            assert state.audio_started.wait(3), "large artwork blocked the first audio request"
            self.close_connection = True
            return
        super().serve()

    def reply(self, status, data=None, cookies=()):
        if self.path == "/api/v1/items/" + site.ITEM and status == 200:
            if self.server.details == 1:
                # The card and the detail describe different images.
                data["cover"] = media.artwork(1)
            else:
                self.server.confirmed_item = data
        super().reply(status, data, cookies)


ptr, txt, num, ms = c.c_void_p, c.c_char_p, c.c_int32, c.c_int64


class Heart(c.Structure):
    _fields_ = [("token", c.c_uint64), ("state", num)]


class Status(c.Structure):
    _fields_ = [("state", num), ("position", ms), ("duration", ms), ("audible", c.c_uint64)]


def measure(lib, root, options, codec):
    handler = CheckingSite if options.verify else TimedSite
    server, worker, env = site.start_site(root, "bench", codec, downloads=True, handler=handler)
    server.home_pair = threading.Barrier(2, timeout=5)
    server.audio_started, server.favorites_started = threading.Event(), threading.Event()
    server.favorites_reloaded, server.removed = threading.Event(), False
    server.output_started, server.badge_started = threading.Event(), threading.Event()
    server.logging_out, server.block_until_logout, server.no_inbox = threading.Event(), False, False
    server.home_error, server.replaced, server.large_cover = None, False, threading.Event()
    server.deny_cover = False
    server.delay, server.audio_rate = options.delay_ms / 1000, options.kib_s * 1024
    server.log, server.ranges_seen = [], []
    server.track_ms = 600000 if options.long_mp3 else 8000
    os.environ.update(env)
    os.environ.pop("SSL_CERT_DIR", None)

    def api(name, result, *args):
        f = getattr(lib, "aud_" + name)
        f.restype, f.argtypes = result, args
        return f

    reader = api("reader_new", ptr)()
    error = api("reader_error", txt, ptr)
    browse = api("reader_browse", ptr, ptr, num, txt, num, num)
    free = api("page_free", None, ptr)
    release = api("album_free", None, ptr)
    status = api("reader_status", Status, ptr)
    control = api("reader_control", num, ptr, num, ms)
    item = site.ITEM.encode()
    results = {}

    def elapsed(start):
        return (time.perf_counter() - start) * 1000

    def home():
        page = browse(reader, 4, b"", 0, 8)
        assert page, error(reader)
        try:
            book = api("page_item_id", txt, ptr, num)
            assert book(page, 0) == site.OTHER.encode()
            assert item in [book(page, i) for i in range(api("page_len", num, ptr)(page))]
        finally:
            free(page)

    def badge(refresh=0):
        data = api("reader_panel", txt, ptr, txt, txt, txt, ms)(reader, b"badge.poll", b"", b"", refresh)
        assert data, error(reader)
        return json.loads(data)

    def read_badge():
        until = time.monotonic() + 3
        while (data := badge())["value"] < 0:
            assert time.monotonic() < until
            time.sleep(.01)
        return data

    def first_output(before, position):
        while True:
            current = status(reader)
            assert current.state in (1, 2), error(reader)
            if current.state == 2 and current.audible > before and current.position >= position:
                return
            assert time.perf_counter() - start < 20, "no PCM output"
            time.sleep(.002)

    try:
        begin = time.perf_counter()
        assert reader and api("reader_login", num, ptr, txt, txt, txt)(
            reader, server.origin.encode(), b"fixture-reader", b"fixture-password"), error(reader)
        start = time.perf_counter()
        home()
        results["home"] = elapsed(start)
        results["login + home"] = elapsed(begin)
        page = browse(reader, 1, b"", 0, 0)
        assert page and server.listening == 1
        free(page)
        if options.verify:
            assert badge()["value"] == -1 and server.badge_started.wait(3)
            assert badge()["value"] == -1
            identity = api("reader_poll_identity", txt, ptr, c.POINTER(num))
            pending = num()
            until = time.monotonic() + 3
            while not (name := identity(reader, c.byref(pending))):
                assert pending.value and time.monotonic() < until, error(reader)
                time.sleep(.01)
            assert name.decode() == "示例读者"
        home()
        start = time.perf_counter()
        album = api("reader_album", ptr, ptr, txt)(reader, item)
        assert album, error(reader)
        results["album"] = elapsed(start)
        album = media.wait_for_jacket(api, reader, album)
        assert api("album_cover", ptr, ptr)(album), error(reader)
        if options.verify:
            assert server.rotations == 1
            assert any(media.artwork(1)["resource_id"] in path for _, path in server.log)
            server.replaced = True
        release(album)

        home()
        if options.verify:
            # A slow 480 px request must not hold back a book that is
            # already visible and has a matching, authorized cover.
            ticket = api("reader_request_thumbnail", c.c_uint64, ptr, txt)(reader, item)
            poll = api("reader_poll_thumbnail", ptr, ptr, c.c_uint64, c.POINTER(num))
            until = time.monotonic() + 3
            while not (image := poll(reader, ticket, c.byref(pending))):
                assert pending.value and time.monotonic() < until, error(reader)
                time.sleep(.01)
            image_data = api("image_bytes", ptr, ptr)
            image_size = api("image_size", c.c_uint32, ptr)
            displayed = c.string_at(image_data(image), image_size(image))
            api("image_free", None, ptr)(image)
        start = time.perf_counter()
        playing = api("reader_play_shelf", ptr, ptr, txt, num)(reader, item, 1)
        assert playing, error(reader)
        results["quick play call"] = elapsed(start)
        if options.verify:
            picture = api("album_cover", ptr, ptr)(playing)
            assert server.large_cover.is_set() and picture
            assert c.string_at(image_data(picture), image_size(picture)) == displayed
        release(playing)
        first_output(0, 0)
        results["quick play to PCM"] = elapsed(start)
        if options.verify:
            assert badge()["value"] == -1
            server.output_started.set()
            assert server.favorites_started.wait(2)
            heart = api("reader_heart", Heart, ptr)
            previous = heart(reader)
            assert previous.state == -1 and previous.token
            removed = api("reader_panel", txt, ptr, txt, txt, txt, ms)(
                reader, b"tracks.remove", item + b"/" + media.TRACK.encode(), b"", 0)
            assert removed and server.favorites_reloaded.wait(3), error(reader)
            until = time.monotonic() + 3
            while (current := heart(reader)).state < 0:
                assert time.monotonic() < until
                time.sleep(.01)
            assert current.state == 0 and current.token != previous.token
            assert not api("reader_like", num, ptr, c.c_uint64, num)(reader, previous.token, 1)
            data = read_badge()
            assert data["value"] == data["flags"] == 1
            server.badge_started.clear()
            server.no_inbox = True
            data = read_badge()
            assert data["value"] == 0 and data["flags"] == 1
            server.no_inbox = False
        if options.listen:
            heard = time.perf_counter()
            while (s := status(reader)).position < options.listen * 1000:
                assert s.state in (1, 2) and elapsed(heard) < 30000, error(reader)
                time.sleep(.01)
            results["output lag"] = elapsed(heard) - options.listen * 1000
        target = 480123 if options.long_mp3 else 4200
        for i in range(2 if options.long_mp3 else 1):
            label = "repeat seek" if i else "seek"
            before = status(reader).audible
            first_request = len(server.ranges_seen)
            start = time.perf_counter()
            assert control(reader, 3, target), error(reader)
            first_output(before, target)
            results[label + " to PCM"] = elapsed(start)
            if options.long_mp3:
                requests = server.ranges_seen[first_request:]
                print(f"{label} requested {sum(b + 1 - a for a, b in requests)} bytes in {len(requests)} range(s)")
                assert target <= status(reader).position < target + 500
        if options.verify:
            # Same book, but an explicit denial must never reuse either
            # the visible thumbnail or the current player's snapshot.
            server.deny_cover = True
            denied = api("reader_play_shelf", ptr, ptr, txt, num)(reader, item, 1)
            assert denied and not api("album_cover", ptr, ptr)(denied), error(reader)
            release(denied)
            again = api("reader_reopen", ptr, ptr)(reader)
            assert again and not api("album_cover", ptr, ptr)(again), error(reader)
            release(again)
        assert control(reader, 0, 0), error(reader)
        assert server.listening == 3
        if options.verify:
            assert sum(path == "me" for _, path in server.log) == 1
            assert any(path == "sync/batches" for _, path in server.log)
            server.home_error = 404
            fallback = browse(reader, 4, b"", 0, 8)
            assert fallback and server.shelves == 1 and api("page_len", num, ptr)(fallback) == 1
            free(fallback)
            server.home_error = 403
            assert not browse(reader, 4, b"", 0, 8) and server.shelves == 1
            assert error(reader).decode() == "站点拒绝访问"
            server.badge_started.clear()
            server.block_until_logout = True
            assert badge(1)["value"] == -1 and server.badge_started.wait(3)
            assert sum(path == "site" for _, path in server.log) == 2
        assert api("reader_logout", num, ptr)(reader), error(reader)
        assert not server.failed and server.starts == server.closes == 1
        assert server.logouts == server.logins == 1
        if options.trace:
            for t, path in sorted(server.log):
                print(f"{(t - begin) * 1000:8.2f} {path}")
            print("ranges", server.ranges_seen)
        return results
    finally:
        api("reader_free", None, ptr)(reader)
        server.shutdown()
        server.server_close()
        worker.join()


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("library", type=Path)
    parser.add_argument("--runs", type=int, default=5)
    parser.add_argument("--delay-ms", type=int, default=100)
    parser.add_argument("--kib-s", type=int, default=0, help="simulate transfer time per audio range")
    parser.add_argument("--format", choices=["wav", "mp3", "m4a", "flac", "ogg", "hls"], default="wav")
    parser.add_argument("--listen", type=int, choices=range(8), default=0, help="listen for N seconds before seeking")
    parser.add_argument("--long-mp3", nargs="?", const="cbr", choices=["cbr", "untagged", "vbr"],
                        help="seek twice to minute 8 of a synthetic 10-minute MP3")
    parser.add_argument("--trace", action="store_true")
    parser.add_argument("--verify", action="store_true", help="exercise overlap, rotation, replacement and denial")
    args = parser.parse_args()
    assert args.runs > 0 and min(args.delay_ms, args.kib_s) >= 0
    media.png()
    library = c.CDLL(str(args.library.resolve()))
    codec = None
    if args.long_mp3:
        args.format = "mp3"
        with tempfile.TemporaryDirectory() as tmp:
            path = Path(tmp) / "long.mp3"
            encoding = ["-q:a", "4"] if args.long_mp3 == "vbr" else ["-b:a", "128k"]
            if args.long_mp3 == "untagged":
                encoding += ["-write_xing", "0"]
            subprocess.run(["ffmpeg", "-v", "error", "-f", "lavfi", "-i",
                            "sine=frequency=290:sample_rate=44100:duration=600", "-ac", "2",
                            "-codec:a", "libmp3lame", *encoding, path], check=True)
            codec = {"data": path.read_bytes(), "mime": "audio/mpeg"}
    elif args.format != "wav":
        import media_formats
        with tempfile.TemporaryDirectory() as tmp:
            codec = media_formats.build(Path(tmp), *next(c for c in media_formats.CODECS if c[0] == args.format))
    samples = []
    for _ in range(args.runs):
        with tempfile.TemporaryDirectory() as tmp:
            samples.append(measure(library, Path(tmp), args, codec))
    if args.verify:
        print("Parallel home authentication, old-site fallback, access denial, cover fallback, notifications, track edits and playback priority passed")
        raise SystemExit(0)
    print(f"{args.runs} runs, {args.format}, {args.delay_ms} ms/response, audio transfer cost at {args.kib_s or 'unlimited'} KiB/s")
    for name in samples[0]:
        print(f"{name:20} {median(row[name] for row in samples):8.2f} ms")
