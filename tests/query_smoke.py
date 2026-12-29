"""Only the one-shot cancellation token crosses threads. All reader calls stay serial."""
import ctypes as c
import os
from pathlib import Path
import sys
import tempfile
import threading
import time
from urllib.parse import parse_qs, urlsplit

import site_smoke as site


class Search(site.Fixture):
    def serve(self):
        server = self.server
        url = urlsplit(self.path)
        term = parse_qs(url.query).get("q", [""])[0]
        if term == "rotation":
            assert self.headers["Cookie"] == site.ACCESS + "a" * 43
            server.expired = True
            return self.reply(401, {"code": "UNAUTHORIZED"})
        if url.path.endswith("/auth/refresh"):
            server.sent.set()
            assert server.cancelled.wait(3)
            # A cancelled caller still has to consume the replacement cookie.
            time.sleep(.1)
        if term in ("headers", "body"):
            assert self.headers["Cookie"] == server.current_access
            if term == "body":
                self.send_response(200)
                self.send_header("Content-Length", "450")
                self.end_headers()
                self.wfile.write(b'{"items":[')
            # Keep this read blocked until the next query reaches the server.
            release = server.release
            server.sent.set()
            assert release.wait(4), "stale query blocked the next page"
            self.close_connection = True
            return
        if term == "森林":
            server.release.set()
        super().serve()


def run(lib, folder):
    server, worker, env = site.start_site(folder, "query-test", downloads=True, handler=Search)
    os.environ.update(env)
    os.environ.pop("SSL_CERT_DIR", None)
    ptr, text, num = c.c_void_p, c.c_char_p, c.c_uint32

    def api(name, result, *args):
        f = getattr(lib, "aud_" + name)
        f.argtypes, f.restype = args, result
        return f

    reader = api("reader_new", ptr)()
    error = api("reader_error", text, ptr)
    query = api("reader_query", ptr, ptr, num, text, num, num, num, text, ptr)
    create = api("page_request_new", ptr)
    cancel = api("page_request_cancel", None, ptr)
    destroy = api("page_request_free", None, ptr)
    release = api("page_free", None, ptr)
    try:
        assert reader and api("reader_login", num, ptr, text, text, text)(
            reader, server.origin.encode(), b"fixture-reader", b"fixture-password"), error(reader)
        for term, flags in [(b"rotation", 0), (b"headers", 0), (b"body", 256)]:
            server.sent, server.cancelled, server.release = (threading.Event() for _ in range(3))
            token = create()
            assert token

            def interrupt():
                if server.sent.wait(3):
                    cancel(token)
                    server.cancelled.set()

            ui = threading.Thread(target=interrupt)
            ui.start()
            try:
                assert not query(reader, 2, term, 0, flags | 1024, 0, None, token)
                assert error(reader).decode() == "已取消上次查询"
                assert server.cancelled.wait(1)
            finally:
                ui.join()
                destroy(token)
            # Legacy calls have no token, and must keep working after cancellation.
            active = api("reader_browse", ptr, ptr, num, text, num, num)(reader, 2, "森林".encode(), 0, 8)
            assert active and server.release.is_set(), error(reader)
            assert api("page_item_id", text, ptr, num)(active, 0) == site.ITEM.encode()
            release(active)
        history = api("reader_panel", text, ptr, text, text, text, c.c_int64)(reader, b"search.history", b"", b"", 0)
        assert history and all(t not in history for t in [b"rotation", b"headers", b"body"])
        assert api("reader_logout", num, ptr)(reader)
        assert server.rotations == server.logins == server.logouts == 1 and not server.failed
        print("Cancelled waiting for headers and mid-body. Refresh finished once, the new page won and history stayed clean.")
    finally:
        api("reader_free", None, ptr)(reader)
        server.shutdown()
        server.server_close()
        worker.join()


if __name__ == "__main__":
    with tempfile.TemporaryDirectory() as tmp:
        run(c.CDLL(str(Path(sys.argv[1]).resolve())), Path(tmp))
