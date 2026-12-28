"""Compare thumbnail latency through the C ABI with a fixed per-request delay."""
import argparse
import ctypes as c
import os
from pathlib import Path
from statistics import median
import tempfile
import threading
import time

import media_fixture
import site_smoke


class Covers(site_smoke.Fixture):
    def serve(self):
        if "/covers/" in self.path:
            with self.server.meter:
                self.server.gets += 1
                self.server.validators += int("If-None-Match" in self.headers)
            time.sleep(self.server.delay)
        super().serve()


def measure(library, root, delay):
    tls = site_smoke.certificate(root)
    server = site_smoke.ThreadingHTTPServer(("127.0.0.1", 0), Covers)
    server.socket = tls.wrap_socket(server.socket, server_side=True)
    server.origin = "https://127.0.0.1:" + str(server.server_port)
    server.meter, server.delay = threading.Lock(), delay
    server.gets = server.validators = server.requests = server.shelves = 0
    server.logins = server.rotations = server.logouts = 0
    server.downloads = server.native_download = server.failed = server.exercise_conflict = False
    server.library_picker = True
    server.images, server.revalidated = set(), set()
    server.codec = server.cover_gate = None
    worker = threading.Thread(target=server.serve_forever, daemon=True)
    worker.start()
    os.environ.update(AUDNEXT_SMOKE_PORT=str(server.server_port), SSL_CERT_FILE=str(root / "ca.pem"),
                      NO_PROXY="127.0.0.1", no_proxy="127.0.0.1", XDG_DATA_HOME=str(root))
    os.environ.pop("SSL_CERT_DIR", None)
    ptr, txt, num = c.c_void_p, c.c_char_p, c.c_int32

    def api(name, result, *args):
        method = getattr(library, "aud_" + name)
        method.restype, method.argtypes = result, args
        return method

    reader = api("reader_new", ptr)()
    error = api("reader_error", txt, ptr)
    start = api("reader_request_thumbnail", c.c_uint64, ptr, txt)
    poll = api("reader_poll_thumbnail", ptr, ptr, c.c_uint64, c.POINTER(num))
    release = api("image_free", None, ptr)

    def page(section, index=0):
        value = api("reader_browse", ptr, ptr, num, txt, num, num)(reader, section, b"", index, 32)
        assert value, error(reader)
        try:
            if section == 2 and index == 0:
                assert api("page_grid", num, ptr)(value)
                book = api("page_item_id", txt, ptr, num)
                return [book(value, i) for i in range(8)]
        finally:
            api("page_free", None, ptr)(value)

    def batch(books):
        before = server.gets, server.validators
        then = time.perf_counter()
        tickets = {start(reader, book) for book in books}
        assert len(tickets) == len(books) and 0 not in tickets
        pending = num()
        while tickets:
            for ticket in list(tickets):
                picture = poll(reader, ticket, c.byref(pending))
                if picture:
                    release(picture)
                    tickets.remove(ticket)
                else:
                    assert pending.value, error(reader)
            if tickets:
                assert time.perf_counter() - then < 20
                time.sleep(.002)
        return ((time.perf_counter() - then) * 1000,
                server.gets - before[0], server.validators - before[1])

    try:
        assert reader and api("reader_login", num, ptr, txt, txt, txt)(
            reader, server.origin.encode(), b"fixture-reader", b"fixture-password"), error(reader)
        page(0)
        books = page(2)
        initial = batch(books)
        repeat = batch(books)
        page(2, 1)
        assert page(2) == books
        back = batch(books)
        assert initial[1:] == (8, 0) and back[1:] == (8, 8)
        assert api("reader_logout", num, ptr)(reader) and not server.failed
        return initial, repeat, back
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
    options = parser.parse_args()
    for i in range(8):
        media_fixture.png(i)  # exclude Python illustration generation
    lib = c.CDLL(str(options.library.resolve()))
    samples = []
    for _ in range(options.runs):
        with tempfile.TemporaryDirectory() as tmp:
            samples.append(measure(lib, Path(tmp), options.delay_ms / 1000))
    print(f"{options.runs} runs, 8 covers, {options.delay_ms} ms per response")
    for label, rows in zip(("cold", "same page", "return"), zip(*samples)):
        print(f"{label:10} median {median(r[0] for r in rows):8.2f} ms, "
              f"{median(r[1] for r in rows)} requests, {median(r[2] for r in rows)} validators")
