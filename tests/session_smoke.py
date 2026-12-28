"""New processes, one TLS origin, one device, no persistent test secrets."""
from pathlib import Path
import json
import os
import subprocess
import sys
import tempfile
import threading
from uuid import UUID
from http.server import ThreadingHTTPServer
from site_smoke import Fixture, certificate, USER, DEVICE, ITEM, OTHER, ACCESS, REFRESH


class SessionServer(Fixture):
    def issue(self):
        server = self.server
        tokens = [chr(97 + server.rotations * 2 + n) * 43 for n in (0, 1)]
        server.access = ACCESS + tokens[0]
        server.refresh = REFRESH + tokens[1]
        fault = server.case if server.rotations == 2 else ""
        self.reply(200, {"user_id": OTHER if fault == "user" else USER,
                         "device": {"device_id": OTHER if fault == "device" else DEVICE}, "transport": "web",
                         "access_expires_at": "2090-01-01T00:00:00Z",
                         "refresh_expires_at": "2091-02-01T00:00:00Z" if fault == "deadline" else "2090-02-01T00:00:00Z"},
                   [server.access + "; Path=/api/v1", server.refresh + "; Path=/api/v1/auth/refresh"])

    def serve(self):
        server = self.server
        server.calls += 1
        assert self.headers.get("Authorization") is None
        assert self.headers.get("Origin") == (server.origin if self.command == "POST" else None)
        cookies = self.headers.get_all("Cookie", [])
        body = self.rfile.read(int(self.headers.get("Content-Length", 0)))
        if self.path == "/api/v1/site":
            assert self.command == "GET" and not cookies
            server.preflights += 1
            if server.case == "preflight" and server.preflights == 2:
                return self.reply(503, {"code": "TEMPORARY_UNAVAILABLE"})
            return self.reply(200, {"setup_required": False, "maintenance": False, "web_playback": True})
        if self.path == "/api/v1/auth/login":
            assert self.command == "POST" and not cookies and not server.logins
            data = json.loads(body)
            assert data["username"] == "fixture-reader" and data["password"] == "fixture-password"
            assert data["transport"] == "web" and "device_id" not in data
            server.logins += 1
            return self.issue()
        assert not body
        if self.path == "/api/v1/auth/refresh":
            assert self.command == "POST" and cookies == [server.refresh]
            server.rotations += 1
            if server.rotations == 2:
                if server.case == "revoked":
                    return self.reply(401, {"code": "UNAUTHORIZED"})
                if server.case == "interrupted":
                    self.close_connection = True
                    return
            return self.issue()
        assert cookies == [server.access]
        if self.path == "/api/v1/me":
            assert self.command == "GET"
            return self.reply(200, {"username": "示例读者", "avatar_id": OTHER})
        if self.path == "/api/v1/me/avatar/" + OTHER:
            return self.avatar()
        if self.path.startswith("/api/v1/me/shelf?"):
            assert self.command == "GET"
            if not server.rotations:
                return self.reply(401, {"code": "UNAUTHORIZED"})
            server.pages += 1
            item = {"item_id": ITEM, "title": "测试专辑", "availability": "available",
                    "card": {"authors": [], "narrators": [], "favorite": True, "has_audio": True,
                             "completed": False, "progress_ms": None}}
            return self.reply(200, {"items": [{"item": item}], "next_cursor": None})
        assert self.path == "/api/v1/auth/logout" and self.command == "POST"
        server.logouts += 1
        return self.reply(204)


def run(folder, app, case=None, previous=None):
    tls = certificate(folder)
    server = ThreadingHTTPServer(("127.0.0.1", 0), SessionServer)
    server.socket = tls.wrap_socket(server.socket, server_side=True)
    server.origin = f"https://127.0.0.1:{server.server_port}"
    server.logins = server.rotations = server.logouts = server.pages = server.calls = 0
    server.failed = False
    server.case, server.preflights = case, 0
    thread = threading.Thread(target=server.serve_forever, daemon=True)
    thread.start()
    env = dict(os.environ, AUDNEXT_SMOKE_PORT=str(server.server_port), SSL_CERT_FILE=str(folder / "ca.pem"),
               NO_PROXY="127.0.0.1", no_proxy="127.0.0.1")
    env.pop("SSL_CERT_DIR", None)
    env["LOCALAPPDATA" if os.name == "nt" else "AUDNEXT_FIXTURE_HOME"] = str(folder)
    desktop = folder / ("Audnext/Desktop" if os.name == "nt" else "Library/Application Support/Audnext/Desktop")
    try:
        if case:
            print("Checking refresh case", case, flush=True)
            env["AUDNEXT_PROTOCOL_CASE"] = case
            subprocess.run(["cargo", "test", "--locked", "--quiet", "-p", "audnext-site", "--test", "automatic",
                            "--", "--ignored"], env=env, check=True, timeout=90)
            assert not server.failed and server.logins == 1
            assert server.rotations == (1 if case in ("expired", "corrupt") else 2)
            assert server.logouts == int(case in ("normal", "preflight", "user", "device", "deadline"))
            return
        def launch(mode):
            print("Checking", mode, flush=True)
            try:
                binary = previous if previous and mode == "remember" else app
                subprocess.run([binary, "--" + mode + "-smoke"], env=env, check=True, timeout=55)
            finally:
                print("Login / rotation / page / sign-out counts", server.logins, server.rotations, server.pages, server.logouts, flush=True)
            assert not server.failed

        launch("remember")
        assert (server.logins, server.rotations, server.logouts, server.pages) == (1, 1, 0, 1)
        assert (desktop / "login/active").is_file()
        devices = {p.name: p.read_bytes() for p in (desktop / "devices").glob("*") if p.is_file()}
        assert list(devices.values()) == [UUID(DEVICE).bytes]
        for path in desktop.rglob("*"):
            if path.is_file():
                content = path.read_bytes()
                assert all(s not in content for s in (b"fixture-password", b"fixture-reader", server.origin.encode(),
                                                       b"a"*43, b"b"*43, b"c"*43, b"d"*43))
        launch("restore")
        assert (server.logins, server.rotations, server.logouts, server.pages) == (1, 2, 1, 2)
        assert not (desktop / "login/active").exists()
        assert devices == {p.name: p.read_bytes() for p in (desktop / "devices").glob("*") if p.is_file()}
        calls = server.calls
        launch("cleared")
        assert server.calls == calls
        print("Protected login, rotated refresh, cold start, explicit sign-out and no automatic retry passed")
    finally:
        server.shutdown()
        server.server_close()
        thread.join()


if __name__ == "__main__":
    cases = ("normal", "expired", "corrupt", "preflight", "user", "device", "deadline", "revoked", "interrupted")
    for case in cases if sys.argv[1] == "--protocol" else [None]:
        with tempfile.TemporaryDirectory() as temp:
            previous = str(Path(sys.argv[3]).resolve()) if sys.argv[2:3] == ["--upgrade-from"] else None
            run(Path(temp), str(Path(sys.argv[1]).resolve()), case, previous)
