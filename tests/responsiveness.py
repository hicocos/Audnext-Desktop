"""Exercise latency regressions by holding individual requests, never the whole site."""
import ctypes as c
import os
import ssl
import sys
import tempfile
import threading
import time
from collections import Counter
from pathlib import Path
from urllib.parse import urlsplit

from assist_fixture import Rule
from latency_bench import Status, TimedSite, media, ms, num, ptr, site, txt

RECENT = "me/continue"
OVERVIEW = "me/library-home"
LARGE = f"media/{media.V}/covers/{media.COVER}/480"
SKIP = f"items/{site.ITEM}/skip-settings"
SYNC = "sync/batches"
DETAIL = "items/" + site.ITEM
MANIFEST = f"{DETAIL}/media-versions/{media.V}/download"
PROGRESS = DETAIL + "/progress"
CREATE = "playback/sessions"
CLOSE = f"{CREATE}/{media.SESSION}/close"
SELECT = f"{CREATE}/{media.SESSION}/playback"


class Gate:
    def __init__(self):
        self.started = threading.Event()
        self.release = threading.Event()


class Controlled(TimedSite):
    def serve(self):
        path = urlsplit(self.path).path.removeprefix("/api/v1/")
        server = self.server
        server.calls[path] += 1
        if getattr(server, "no_sync", False) and path.startswith(SYNC):
            self.rfile.read(int(self.headers.get("Content-Length", 0)))
            if self.command == "GET":
                return self.reply(404, {"code": "NOT_FOUND"})
            return self.reply(503, {"code": "TEMPORARY_UNAVAILABLE"})
        if path == MANIFEST and getattr(server, "overlap_grant", False):
            wait(lambda: server.calls[PROGRESS] > 0)
        gate = server.hold.pop(path, None)
        if gate:
            gate.started.set()
            assert gate.release.wait(6), f"{path} blocked unrelated work"
        if code := server.failures.pop(path, None):
            return self.reply(code, {"code": "FORBIDDEN" if code == 403 else "TEMPORARY_UNAVAILABLE"})
        try:
            super().serve()
        except (BrokenPipeError, ConnectionResetError, ssl.SSLEOFError):
            if not gate or path not in (DETAIL, MANIFEST, SKIP):
                raise
            self.close_connection = True


class Download(c.Structure):
    _fields_ = [("state", num), ("allowed", num), ("bytes", ms), ("total", ms),
                ("done", num), ("count", num), ("until", ms), ("local", num), ("pending", num)]


class Rate(c.Structure):
    _fields_ = [("token", c.c_uint64), ("percent", num), ("standard", num), ("independent", num)]


def wait(predicate):
    deadline = time.monotonic() + 4
    while not predicate():
        assert time.monotonic() < deadline, "fixture timed out"
        time.sleep(.01)


def check(lib, folder, case="home"):
    server, worker, env = site.start_site(folder, "overlap", downloads=True, handler=Controlled)
    server.delay, server.audio_rate = .01, 0
    server.log, server.ranges_seen = [], []
    server.calls, server.hold, server.failures = Counter(), {}, {}
    gates = []
    server.parts, server.releases, server.chunk_delay = [], 0, 0
    server.download_data = media.AUDIO
    os.environ.update(env)
    os.environ.pop("SSL_CERT_DIR", None)

    def hold(path):
        gate = server.hold[path] = Gate()
        gates.append(gate)
        return gate

    def api(name, result, *args):
        f = getattr(lib, "aud_" + name)
        f.restype, f.argtypes = result, args
        return f

    reader = api("reader_new", ptr)()
    error = api("reader_error", txt, ptr)
    query = api("reader_browse", ptr, ptr, num, txt, num, num)
    pending = api("reader_home_status", num, ptr)
    status = api("reader_status", Status, ptr)
    control = api("reader_control", num, ptr, num, ms)
    revision = api("reader_jacket_revision", c.c_uint64, ptr)
    release = api("album_free", None, ptr)
    picture = api("album_cover", ptr, ptr)
    play = api("reader_play_shelf", ptr, ptr, txt, num)
    item = site.ITEM.encode()

    def thumbnail(key):
        token = api("reader_request_thumbnail", c.c_uint64, ptr, txt)(reader, key)
        assert token
        poll = api("reader_poll_thumbnail", ptr, ptr, c.c_uint64, c.POINTER(num))

        def done():
            loading = num()
            image = poll(reader, token, c.byref(loading))
            if image:
                api("image_free", None, ptr)(image)
                return True
            assert loading.value, error(reader)
        wait(done)

    def home(fresh=True):
        page = query(reader, 4, b"", 0, 8 if fresh else 0)
        assert page, error(reader)
        try:
            key = api("page_item_id", txt, ptr, num)
            ids = [key(page, i) for i in range(api("page_len", num, ptr)(page))]
            assert len(ids) == len(set(ids))
            return ids
        finally:
            api("page_free", None, ptr)(page)

    try:
        assert reader and api("reader_login", num, ptr, txt, txt, txt)(
            reader, server.origin.encode(), b"fixture-reader", b"fixture-password"), error(reader)
        if case != "home":
            assert item in home()
            if case == "detail":
                art, rule = hold(LARGE), hold(SKIP)
                server.skip.update(revision=1, intro_seconds=2)
            album = api("reader_album", ptr, ptr, txt)(reader, item)
            assert album and api("album_count", num, ptr)(album) == 2
            release(album)
            start = api("reader_play", num, ptr, ms, num)
            download = api("reader_download", num, ptr, num)
            if case == "detail":
                assert art.started.wait(1) and rule.started.wait(1)
                poll = api("reader_poll_album", ptr, ptr, c.POINTER(num))
                loading = num()
                assert not poll(reader, c.byref(loading)) and loading.value
                art.release.set()

                def updated():
                    if result := poll(reader, c.byref(loading)):
                        try:
                            assert picture(result)
                            return True
                        finally:
                            release(result)
                    assert loading.value

                wait(updated)
                assert loading.value
                rule.release.set()
                wait(updated)
                assert not loading.value and api("reader_skip", Rule, ptr)(reader).intro == 2
                assert server.calls[LARGE] == server.calls[SKIP] == 1
                saving = hold(SKIP)
                assert api("reader_set_skip", num, ptr, ms, num, num)(reader, 1, 0, 0)
                assert saving.started.wait(2)
                assert start(reader, 0, 1)
                wait(lambda: status(reader).audible > 0)
                assert api("reader_set_skip", num, ptr, ms, num, num)(reader, 1, 1, 0)
                saving.release.set()
                wait(lambda: api("reader_skip", Rule, ptr)(reader).revision == 3)
                assert server.skip["intro_seconds"] == 1 and api("reader_skip", Rule, ptr)(reader).state == 0
                assert control(reader, 0, 0)
                print("Directory, late art and rules, and playback during a held settings write passed")
            elif case == "downloads":
                for path in (DETAIL, MANIFEST):
                    blocked = hold(path)
                    assert download(reader, 1) and blocked.started.wait(2)
                    assert download(reader, 2) and download(reader, 3), error(reader)
                    blocked.release.set()
                assert download(reader, 1)

                state = api("reader_download_state", Download, ptr)
                wait(lambda: state(reader).state == 4)
                page = query(reader, 3, b"", 0, 8)
                assert page
                api("page_free", None, ptr)(page)
                server.overlap_grant = True
                rule = hold(SKIP)
                album = play(reader, item, 1)
                assert album and rule.started.wait(1), error(reader)
                release(album)
                wait(lambda: status(reader).audible > 0)
                assert server.calls[PROGRESS] == 1 and not server.ranges
                rule.release.set()
                assert control(reader, 0, 0)
                print("Cancellation before file ranges and overlapping local playback checks passed")
            elif case == "resume":
                server.no_sync = True
                assert start(reader, 5200, 1)
                wait(lambda: status(reader).position >= 5500)
                assert control(reader, 1, 0)
                pos = status(reader).position
                assert control(reader, 0, 0)
                wait(lambda: server.calls[SYNC] > 0)
                for target, expected in [(-1, pos), (2300, 2300)]:
                    assert start(reader, target, 1)
                    wait(lambda: status(reader).audible > 0)
                    assert server.start_position["book_ms"] == expected
                    assert control(reader, 0, 0)
                print("Pending same-edition stop position and explicit override survived a sync outage")
            else:
                # The server must eventually close every allocated slot. A
                # queued and cancelled play must not consume a second one.
                held = hold(case)
                assert start(reader, 0, 1)
                if case != CREATE:
                    wait(lambda: status(reader).audible > 0)
                if case == SELECT:
                    assert control(reader, 3, 4600)
                if case != CLOSE:
                    assert held.started.wait(2)
                assert control(reader, 0, 0)
                assert held.started.wait(2) and status(reader).state == 0
                assert item in home()
                queued = play(reader, item, 1)
                assert queued, error(reader)
                release(queued)
                time.sleep(.1)
                assert server.calls[CREATE] == 1
                assert control(reader, 0, 0)
                held.release.set()
                wait(lambda: server.closes == 1)
                assert server.starts == 1
                print("Stopped and superseded a queued player during", case.rsplit("/", 1)[-1])
            assert api("reader_logout", num, ptr)(reader), error(reader)
            assert not server.failed and server.starts == server.closes
            return

        for slow, peer in [(OVERVIEW, RECENT), (RECENT, OVERVIEW)]:
            gate = hold(slow)
            partial = home()
            assert gate.started.wait(1) and pending(reader) == 1
            assert (item in partial) == (slow == RECENT)
            key = item if slow == RECENT else site.OTHER.encode()
            thumbnail(key)
            before = server.calls.copy()
            gate.release.set()
            wait(lambda: pending(reader) == 2)
            full = home(False)
            assert pending(reader) == 0 and full[0] == site.OTHER.encode() and item in full
            assert api("reader_home_cover_retained", num, ptr, num)(reader, full.index(key))
            thumbnail(key)
            assert all(server.calls[k] == before[k] for k in (RECENT, OVERVIEW))
            assert not any("/covers/" in path for path in (server.calls - before))

            # Refresh after a temporary error retries just the missing half.
            server.failures[slow] = 503
            assert home() == partial and pending(reader) == 0
            before = server.calls.copy()
            assert home() == full
            assert server.calls[slow] == before[slow] + 1 and server.calls[peer] == before[peer]
        gate = hold(OVERVIEW)
        server.failures[OVERVIEW] = 403
        assert home() and pending(reader) == 1
        gate.release.set()
        wait(lambda: pending(reader) == 2)
        assert not query(reader, 4, b"", 0, 0) and pending(reader) == 0
        assert error(reader).decode() == "站点拒绝访问"
        assert not server.shelves
        assert item in home()
        print("Partial home in either order, merge, selective retry and late access denial passed")

        # Neither a cold image nor an intro preference may stall a playable row.
        art, rule = hold(LARGE), hold(SKIP)
        server.skip.update(revision=1, intro_seconds=3)
        album = play(reader, item, 1)
        assert album and not picture(album), error(reader)
        release(album)
        wait(lambda: status(reader).audible > 0)
        assert art.started.is_set() and rule.started.is_set()
        token = api("reader_rate", Rate, ptr, num)(reader, 1).token
        skip = api("reader_playing_skip", Rule, ptr, c.c_uint64)
        assert token and skip(reader, token).intro == 0
        art.release.set()
        rule.release.set()
        wait(lambda: status(reader).state == 2 and revision(reader) and skip(reader, token).intro == 3)
        assert status(reader).position < 3000
        updated = api("reader_playing", ptr, ptr)(reader)
        assert updated and picture(updated)
        release(updated)
        assert server.calls[LARGE] == server.calls[SKIP] == 1
        print("Cold jacket and late skip rule completed after first audio without an extra GET or seek")

        sync = hold(SYNC)
        assert control(reader, 1, 0) and sync.started.wait(3)
        paused = status(reader)
        assert paused.state == 3
        assert control(reader, 6, 4200)
        wait(lambda: status(reader).position >= 4200 and status(reader).audible > paused.audible)
        assert control(reader, 0, 0)
        sync.release.set()
        assert api("reader_logout", num, ptr)(reader), error(reader)
        assert not server.failed and server.starts == server.closes == server.logouts == 1
        assert server.synchronized[-1]["action"] == "stop"
        assert any(e["action"] == "seek" for e in server.synchronized)
        print("A held progress batch allowed a seek, resumed output and stop with complete receipts")
    finally:
        for gate in gates:
            gate.release.set()
        api("reader_free", None, ptr)(reader)
        server.shutdown()
        server.server_close()
        worker.join()


if __name__ == "__main__":
    media.png()
    library = c.CDLL(str(Path(sys.argv[1]).resolve()))
    for scenario in ("home", "detail", "downloads", "resume", CREATE, SELECT, CLOSE):
        with tempfile.TemporaryDirectory() as tmp:
            check(library, Path(tmp), scenario)
