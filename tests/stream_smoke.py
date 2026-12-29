"""Sustain accelerated playback through a track change, interrupted ranges and shelf refreshes."""
import argparse
from collections import Counter
import ctypes as c
import os
from pathlib import Path
import subprocess
import tempfile
import time

from latency_bench import Status, TimedSite, ms, num, ptr, txt
import site_smoke as site


class InterruptedSite(TimedSite):
    def serve(self):
        state = self.server
        span = self.headers.get("Range")
        if not span:
            return super().serve()
        assert self.headers["Cookie"] == state.current_access
        key = (self.path, span)
        state.attempts[key] += 1
        if state.attempts[key] != 1 or len(state.attempts) % 7:
            return super().serve()
        # Fail the first attempt only. A retry must name the identical range.
        state.faults.add(key)
        time.sleep(state.delay)
        mode = len(state.faults) % 4
        if mode == 0:
            self.wfile.write(b"HTTP/1.1 206 Partial Content\r\nContent-Type: audio/mpeg\r\n")
            self.close_connection = True
        elif mode == 1:
            a, b = map(int, span.removeprefix("bytes=").split("-"))
            data = state.codec["data"]
            self.send_response(206)
            self.send_header("Content-Type", "audio/mpeg")
            self.send_header("ETag", '"sample"')
            self.send_header("Content-Range", f"bytes {a}-{b}/{len(data)}")
            self.send_header("Content-Length", str(b - a + 1))
            self.end_headers()
            self.wfile.write(data[a:a + min(12, b - a)])
            self.close_connection = True
        else:
            self.reply(503 if mode == 2 else 502, {"code": "TEMPORARY_UNAVAILABLE"})


def run(library, folder, seconds, speed):
    audio = folder / "signal.mp3"
    subprocess.run(["ffmpeg", "-v", "error", "-f", "lavfi", "-i",
                    f"sine=frequency=290:sample_rate=44100:duration={seconds}", "-ac", "2",
                    "-codec:a", "libmp3lame", "-b:a", "128k", audio], check=True)
    codec = {"data": audio.read_bytes(), "mime": "audio/mpeg"}
    server, thread, env = site.start_site(folder, "stream", codec, downloads=True, handler=InterruptedSite)
    server.track_ms = seconds * 1000
    server.delay, server.audio_rate = .08, 64 * 1024
    server.log, server.ranges_seen = [], []
    server.attempts, server.faults = Counter(), set()
    os.environ.update(env)
    os.environ.pop("SSL_CERT_DIR", None)

    def api(name, result, *args):
        call = getattr(library, "aud_" + name)
        call.argtypes, call.restype = args, result
        return call

    reader = api("reader_new", ptr)()
    error = api("reader_error", txt, ptr)
    status = api("reader_status", Status, ptr)
    request = api("reader_request_thumbnail", c.c_uint64, ptr, txt)
    poll = api("reader_poll_thumbnail", ptr, ptr, c.c_uint64, c.POINTER(num))

    def home():
        page = api("reader_browse", ptr, ptr, num, txt, num, num)(reader, 4, b"", 0, 8)
        assert page, error(reader)
        try:
            item = api("page_item_id", txt, ptr, num)
            return {item(page, i) for i in range(api("page_len", num, ptr)(page))}
        finally:
            api("page_free", None, ptr)(page)

    def refresh_covers():
        active = {ticket for key in home() if (ticket := request(reader, key))}
        count = len(active)
        until = time.monotonic() + 5
        while active:
            assert time.monotonic() < until
            for ticket in list(active):
                pending = num()
                image = poll(reader, ticket, c.byref(pending))
                if image:
                    api("image_free", None, ptr)(image)
                    active.remove(ticket)
                else:
                    assert pending.value, error(reader)
            time.sleep(.01)
        return count

    try:
        assert reader and api("reader_login", num, ptr, txt, txt, txt)(
            reader, server.origin.encode(), b"fixture-reader", b"fixture-password"), error(reader)
        assert api("reader_speed", num, ptr, num)(reader, speed * 100)
        assert site.ITEM.encode() in home()
        album = api("reader_play_shelf", ptr, ptr, txt, num)(reader, site.ITEM.encode(), 1)
        assert album, error(reader)
        api("album_free", None, ptr)(album)
        duration = 2 * server.track_ms
        until = time.monotonic() + duration / (speed * 1000) * 1.25 + 20
        last, covers, next_refresh = 0, 0, 0
        while True:
            current = status(reader)
            assert current.state in (1, 2, 4) and current.duration == duration, error(reader)
            assert last <= current.position <= duration and not server.failed
            last = current.position
            if current.state == 4:
                break
            assert time.monotonic() < until, "playback did not finish"
            if current.audible and time.monotonic() >= next_refresh and last < duration - 5000:
                next_refresh = time.monotonic() + 20
                covers += refresh_covers()
            time.sleep(.04)

        assert api("reader_control", num, ptr, num, ms)(reader, 0, 0), error(reader)
        assert api("reader_logout", num, ptr)(reader), error(reader)
        heard = sum(e["listened_ms"] for e in server.synchronized if e["action"] == "listen")
        print(f"{speed}x: {last} ms media, {heard} ms heard, {len(server.attempts)} ranges, "
              f"{len(server.faults)} interruptions, {covers} covers")
        assert not server.failed and server.completed and server.seeks == 1 and covers
        assert server.logins == server.logouts == server.starts == server.closes == 1
        assert server.faults and all(n == 1 + (k in server.faults) for k, n in server.attempts.items())
        # Count samples delivered, not wall time spent waiting or buffering.
        assert current.audible and last == duration and abs(heard - duration / speed) < 100
    finally:
        api("reader_free", None, ptr)(reader)
        server.shutdown()
        server.server_close()
        thread.join()


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("library", type=Path)
    parser.add_argument("--speed", type=int, choices=(2, 3), default=3)
    parser.add_argument("--seconds", type=int, default=60, help="length of each of two synthetic tracks")
    options = parser.parse_args()
    assert 60 <= options.seconds <= 1800
    with tempfile.TemporaryDirectory() as root:
        run(c.CDLL(str(options.library.resolve())), Path(root), options.seconds, options.speed)
