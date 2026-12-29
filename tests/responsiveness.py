"""Exercise latency regressions by holding individual requests, never the whole site."""
import ctypes as c
import os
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


class Gate:
    def __init__(self):
        self.started = threading.Event()
        self.release = threading.Event()


class Controlled(TimedSite):
    def serve(self):
        path = urlsplit(self.path).path.removeprefix("/api/v1/")
        server = self.server
        server.calls[path] += 1
        if gate := server.hold.pop(path, None):
            gate.started.set()
            assert gate.release.wait(6), f"{path} blocked unrelated work"
        if code := server.failures.pop(path, None):
            return self.reply(code, {"code": "FORBIDDEN" if code == 403 else "TEMPORARY_UNAVAILABLE"})
        super().serve()


class Rate(c.Structure):
    _fields_ = [("token", c.c_uint64), ("percent", num), ("standard", num), ("independent", num)]


def wait(predicate):
    deadline = time.monotonic() + 4
    while not predicate():
        assert time.monotonic() < deadline, "fixture timed out"
        time.sleep(.01)


def check(lib, folder):
    server, worker, env = site.start_site(folder, "overlap", downloads=True, handler=Controlled)
    server.delay, server.audio_rate = .01, 0
    server.log, server.ranges_seen = [], []
    server.calls, server.hold, server.failures = Counter(), {}, {}
    gates = []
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
        for slow, peer in [(OVERVIEW, RECENT), (RECENT, OVERVIEW)]:
            gate = hold(slow)
            partial = home()
            assert gate.started.wait(1) and pending(reader) == 1
            assert (item in partial) == (slow == RECENT)
            before = server.calls.copy()
            gate.release.set()
            wait(lambda: pending(reader) == 2)
            full = home(False)
            assert pending(reader) == 0 and full[0] == site.OTHER.encode() and item in full
            assert all(server.calls[k] == before[k] for k in (RECENT, OVERVIEW))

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
    with tempfile.TemporaryDirectory() as tmp:
        check(c.CDLL(str(Path(sys.argv[1]).resolve())), Path(tmp))
