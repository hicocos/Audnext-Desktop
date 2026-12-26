"""Local HTTPS fixture for the real Swift, C++ and Rust front ends. No site credentials."""
import ctypes as c
import json
import os
from pathlib import Path
import ssl
import subprocess
import sys
import tempfile
import threading
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from urllib.parse import urlsplit, parse_qs

DEVICE = "10000000-0000-4000-8000-000000000041"
USER = "10000000-0000-4000-8000-000000000042"
ITEM = "10000000-0000-4000-8000-000000000043"
OTHER = "10000000-0000-4000-8000-000000000044"
ACCESS = "__Secure-audiobook-access="
REFRESH = "__Secure-audiobook-refresh="
CURSOR = "test+cursor/next=?&"


def certificate(folder):
    # The local root is trusted only by the process under test.
    def openssl(*args):
        subprocess.run(["openssl", *args], cwd=folder, check=True, stderr=subprocess.PIPE)

    (folder / "cert.cnf").write_text(
        "[req]\ndistinguished_name=dn\nprompt=no\n[dn]\nCN=local-fixture\n"
        "[root]\nbasicConstraints=critical,CA:TRUE\nkeyUsage=critical,keyCertSign\n"
        "[server]\nbasicConstraints=critical,CA:FALSE\nsubjectAltName=IP:127.0.0.1\n"
        "keyUsage=digitalSignature,keyEncipherment\nextendedKeyUsage=serverAuth\n"
    )
    openssl("req", "-x509", "-nodes", "-newkey", "rsa:2048", "-days", "1", "-keyout", "ca.key",
            "-out", "ca.pem", "-config", "cert.cnf", "-extensions", "root")
    openssl("req", "-nodes", "-newkey", "rsa:2048", "-keyout", "server.key",
            "-out", "server.csr", "-config", "cert.cnf", "-subj", "/CN=localhost")
    openssl("x509", "-req", "-in", "server.csr", "-CA", "ca.pem", "-CAkey", "ca.key",
            "-set_serial", "2", "-days", "1", "-out", "server.pem",
            "-extfile", "cert.cnf", "-extensions", "server")
    context = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
    context.load_cert_chain(folder / "server.pem", folder / "server.key")
    return context


class Fixture(BaseHTTPRequestHandler):
    def log_message(self, *args):
        pass

    def reply(self, status, data=None, cookies=()):
        body = json.dumps(data).encode() if data is not None else b""
        self.send_response(status)
        self.send_header("Content-Type", "application/json")
        self.send_header("Content-Length", str(len(body)))
        for value in cookies:
            self.send_header("Set-Cookie", value + "; Max-Age=900; Secure; HttpOnly; SameSite=Strict")
        self.end_headers()
        self.wfile.write(body)

    def auth(self, rotated):
        self.reply(200, {
            "user_id": USER, "device": {"device_id": DEVICE}, "transport": "web",
            "access_expires_at": "2090-01-01T00:00:00Z", "refresh_expires_at": "2090-02-01T00:00:00Z",
        }, [ACCESS + ("c" if rotated else "a") * 43 + "; Path=/api/v1",
            REFRESH + ("d" if rotated else "b") * 43 + "; Path=/api/v1/auth/refresh"])

    def serve(self):
        state = self.server
        url = urlsplit(self.path)
        query = parse_qs(url.query)
        assert url.path.startswith("/api/v1/")
        path = url.path[len("/api/v1/"):]
        assert self.headers.get("Authorization") is None
        assert self.headers.get("Origin") == (None if self.command == "GET" else state.origin)
        cookies = self.headers.get_all("Cookie", [])
        body = self.rfile.read(int(self.headers.get("Content-Length", 0)))
        if path == "site":
            assert self.command == "GET" and not cookies
            return self.reply(200, {"setup_required": False, "maintenance": False, "web_playback": True})
        if path == "auth/login":
            assert self.command == "POST" and not cookies
            data = json.loads(body)
            assert data["username"] == "fixture-reader" and data["password"] == "fixture-password"
            assert data["transport"] == "web" and data["device_name"] == "Audnext Desktop"
            if state.logins:
                assert data["device_id"] == DEVICE
            else:
                assert "device_id" not in data
            state.logins += 1
            state.expired = False
            return self.auth(False)
        assert not body
        if path == "auth/refresh":
            assert self.command == "POST" and cookies == [REFRESH + "b" * 43]
            assert state.expired and state.rotations < state.logins
            state.rotations += 1
            return self.auth(True)
        if not state.expired:
            assert cookies == [ACCESS + "a" * 43] and path == "me/shelf"
            state.expired = True
            return self.reply(401, {"code": "UNAUTHORIZED"})
        assert cookies == [ACCESS + "c" * 43]
        if path == "auth/logout":
            assert self.command == "POST"
            state.logouts += 1
            return self.reply(204)
        if path == "me/shelf/" + ITEM:
            if self.command == "PUT":
                state.saved = True
                state.added += 1
                return self.reply(200, {"item": {"item_id": ITEM}})
            assert self.command == "DELETE" and state.saved
            state.saved = False
            return self.reply(204)
        assert self.command == "GET" and query["limit"] == ["50"]
        if path == "me/continue":
            assert query["preview"] == ["true"]
            state.listening += 1
            return self.reply(200, {"items": [{"item_id": OTHER, "title": "在听示例",
                                               "position": {"book_ms": 250}, "preview": {"duration_ms": 1000}}],
                                    "next_cursor": None})
        assert query["cards"] == ["true"]
        following = None
        if path == "me/shelf":
            assert query["recent"] == ["true"] and "cursor" not in query
            title, uid, saved = "收藏示例", OTHER, True
            state.shelves += 1
        else:
            assert path == "items" and query["has_audio"] == ["true"]
            if "q" in query:
                assert query["q"] == ["森林"] and query["sort"] == ["relevance"]
                if "cursor" in query:
                    assert query["cursor"] == [CURSOR]
                    state.deep += 1
                    title, uid, saved = "森林回声", OTHER, True
                else:
                    title, uid, saved, following = "森林来信", ITEM, state.saved, CURSOR
            else:
                assert query["sort"] == ["title"] and "cursor" not in query
                title, uid, saved = "书库示例", ITEM, state.saved
        book = {"item_id": uid, "title": title, "availability": "available",
                "card": {"authors": ["林舟"], "narrators": ["闻溪"], "favorite": saved,
                         "has_audio": True, "completed": False, "progress_ms": None}}
        self.reply(200, {"items": [{"item": book} if path == "me/shelf" else book],
                         "next_cursor": following})

    def handle_api(self):
        try:
            self.serve()
        except Exception:
            self.server.failed = True
            raise

    do_POST = do_GET = do_PUT = do_DELETE = handle_api


def smoke_library(library, origin):
    lib = c.CDLL(library)
    ptr, text, num = c.c_void_p, c.c_char_p, c.c_int32

    def method(name, result, *args):
        func = getattr(lib, "aud_" + name)
        func.restype, func.argtypes = result, args
        return func

    new = method("reader_new", ptr)
    login = method("reader_login", num, ptr, text, text, text)
    active = method("reader_active", num, ptr)
    page = method("reader_page", ptr, ptr, num, text, num)
    error = method("reader_error", text, ptr)
    item = method("page_item_id", text, ptr, num)
    favorite = method("reader_favorite", num, ptr, text, num)
    saved = method("page_favorite", num, ptr, num)
    title = method("page_title", text, ptr, num)
    more = method("page_has_next", num, ptr)
    free_page = method("page_free", None, ptr)
    logout = method("reader_logout", num, ptr)
    free = method("reader_free", None, ptr)

    # Two separate client lifetimes verify persistent device reuse without a password store.
    for attempt in range(2):
        reader = new()
        assert reader

        def load(section, query="", index=0):
            result = page(reader, section, query.encode(), index)
            assert result, error(reader).decode()
            try:
                return (item(result, 0), title(result, 0).decode(), saved(result, 0), more(result))
            finally:
                free_page(result)

        try:
            assert login(reader, origin.encode(), b"fixture-reader", b"fixture-password"), error(reader).decode()
            assert active(reader) and load(0)[2] == 1
            assert load(1)[2] == -1
            assert load(2)[2] == 0
            assert not favorite(reader, OTHER.encode(), 1)
            assert favorite(reader, ITEM.encode(), 1)
            assert load(2)[2] == 1
            assert favorite(reader, ITEM.encode(), 0)
            assert load(2, "森林")[3]
            assert load(2, "森林", 1)[1:] == ("森林回声", 1, 0)
            assert not page(reader, 0, b"", 1)
            assert load(2, "森林")[1] == "森林来信"
            assert logout(reader) and not active(reader)
            assert not page(reader, 2, b"", 0)
        finally:
            free(reader)


def main(folder, program):
    tls = certificate(folder)
    server = ThreadingHTTPServer(("127.0.0.1", 0), Fixture)
    server.socket = tls.wrap_socket(server.socket, server_side=True)
    server.origin = "https://127.0.0.1:" + str(server.server_port)
    server.logins = server.rotations = server.logouts = 0
    server.shelves = server.listening = server.deep = server.added = 0
    server.saved = server.failed = False
    thread = threading.Thread(target=server.serve_forever, daemon=True)
    thread.start()
    env = dict(os.environ, AUDNEXT_SMOKE_PORT=str(server.server_port), SSL_CERT_FILE=str(folder / "ca.pem"),
               NO_PROXY="127.0.0.1", no_proxy="127.0.0.1", XDG_DATA_HOME=str(folder))
    env.pop("SSL_CERT_DIR", None)
    try:
        if program.endswith(".so"):
            subprocess.run([sys.executable, __file__, program, server.origin], env=env, check=True, timeout=45)
            expected = 2
        else:
            # Run the real UI with a temporary per-user directory.
            env["LOCALAPPDATA" if os.name == "nt" else "HOME"] = str(folder)
            subprocess.run([program, "--site-smoke"], env=env, check=True, timeout=60)
            expected = 1
        assert not server.failed and server.logins == server.rotations == server.logouts == expected
        assert server.shelves and server.listening and server.deep and server.added
        print("HTTPS login, rotation, favorites, listening, Unicode search, cursor paging and logout passed")
    finally:
        server.shutdown()
        server.server_close()
        thread.join()


if __name__ == "__main__":
    if len(sys.argv) == 3:
        smoke_library(sys.argv[1], sys.argv[2])
    else:
        with tempfile.TemporaryDirectory() as root:
            main(Path(root), str(Path(sys.argv[1]).resolve()))
