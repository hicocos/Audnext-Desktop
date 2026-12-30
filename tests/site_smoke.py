"""Local HTTPS fixture for the real Swift, C++ and Rust front ends. No site credentials."""
import ctypes as c
import media_fixture as media
import catalog_fixture as catalog
import progress_fixture as sync
import offline_fixture as offline
import reading_fixture as reading
import json
import os
from pathlib import Path
import ssl
import subprocess
import sys
import tempfile
import threading
import time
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

    def avatar(self):
        # A synthetic illustration shared by the two native login fixtures.
        assert self.command == "GET"
        photo = Path(__file__).with_name("reader.jpg").read_bytes()
        self.send_response(200)
        self.send_header("Content-Type", "image/jpeg")
        self.send_header("Cache-Control", "private, no-store")
        self.send_header("Content-Length", str(len(photo)))
        self.end_headers()
        self.wfile.write(photo)

    def auth(self, rotated):
        access, refresh = ("e", "f") if self.server.second_rotation else ("c", "d") if rotated else ("a", "b")
        self.server.current_access = ACCESS + access * 43
        self.reply(200, {
            "user_id": OTHER if self.server.mode == "other-profile" or (rotated and self.server.mode == "wrong-user") else USER,
            "device": {"device_id": OTHER if rotated and self.server.mode == "wrong-device" else DEVICE},
            "transport": "web",
            "access_expires_at": "2090-01-01T00:00:00Z", "refresh_expires_at": "2090-02-01T00:00:00Z",
        }, [self.server.current_access + "; Path=/api/v1",
            REFRESH + refresh * 43 + "; Path=/api/v1/auth/refresh"])

    def serve(self):
        state = self.server
        state.requests += 1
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
            return self.reply(200, {"setup_required": False, "maintenance": False, "web_playback": True,
                                    "presence_state": state.exercise_conflict and not state.logins,
                                    "recent_item_sort": state.native_download or not state.logins, "telegram_service": "fixture_bot",
                                    "registration": "invite", "registration_email_required": True,
                                    **({"telegram_bot": "fixture_bot"} if getattr(state, "mode", "") == "challenge" else {}),
                                    **({"geetest": {"language": "zho", "timeout_ms": 7500,
                                       "hide_success": False, "outside_close": True,
                                       "scenes": {s: {"mode": "slide", "captcha_id": "a"*32, "after": 1}
                                                  for s in ("login", "recover", "registration_code", "join")}}}
                                       if getattr(state,"mode","") == "challenge" else {}),
                                    **({"name": "演示书房", "announcement": "本周上架森林与海岸系列。",
                                        "site_messages": True, "track_favorites": True}
                                       if state.native_download else {}),
                                    **({"collection_tracks": True, "collection_group_moves": True}
                                       if state.downloads and state.fault != "disabled" else {}),
                                    "web_download": state.downloads and state.fault != "disabled"})
        if path == "geetest/challenge":
            assert not cookies and self.command == "POST"
            assert json.loads(body) == {"scene": getattr(state, "scene", "login")}
            return self.reply(200, {"mode": "slide", "captcha_id": "a"*32, "risk_type": "synthetic</script>"})
        if path in ("auth/registration-code", "auth/join"):
            assert not cookies and self.command == "POST"
            fields = json.loads(body)
            verify = fields.pop("geetest", None)
            assert fields.pop("telegram") == {"code": "ABCD-EF23-GH45"}
            assert fields.pop("email") == "reader@example.invalid"
            assert fields.pop("invite") == "XYZA-2345-6789"
            mail = path.endswith("-code")
            if mail:
                assert not fields
            else:
                assert fields == {"username": "challenge", "password": "only-a-fixture", "email_code": "012345"}
            if not verify:
                state.scene = "registration_code" if mail else "join"
                return self.reply(403, {"code": "GEETEST_REQUIRED"})
            assert verify["pass_token"] == "fixture"
            state.scene = "login"
            if mail:
                return self.reply(204)
            return self.reply(201, {"user_id": USER})
        if path == "auth/recover":
            assert not cookies and self.command == "POST"
            fields = json.loads(body)
            assert fields["code"] == "X" * 43 and fields["username"] == "challenge"
            assert fields["password"] == "test-reset-only"
            if "geetest" not in fields:
                state.scene = "recover"
                return self.reply(403, {"code": "GEETEST_REQUIRED"})
            assert fields["geetest"]["pass_token"] == "fixture"
            state.scene = "login"
            return self.reply(204)
        if path == "auth/login":
            assert self.command == "POST" and not cookies
            data = json.loads(body)
            state.mode = data["username"]
            assert data["password"] == "fixture-password"
            assert data["transport"] == "web" and data["device_name"] == "Audnext Desktop"
            if state.mode == "challenge":
                if "telegram" not in data:
                    assert "geetest" not in data
                    return self.reply(403, {"code": "TELEGRAM_BINDING_REQUIRED"})
                assert data["telegram"] == {"code": "AAAA-BBBB-CCCC"}
                if "geetest" not in data:
                    return self.reply(403, {"code": "GEETEST_REQUIRED"})
                assert data["geetest"] == dict(lot_number="test", captcha_output="synthetic",
                                              pass_token="fixture", gen_time="1700000000")
                return self.reply(403, {"code": "GEETEST_FAILED"})
            if state.mode == "bad-login":
                return self.reply(401, {"code": "UNAUTHORIZED", "message": "do not expose this text"})
            if state.mode == "full":
                return self.reply(429, {"code": "QUOTA_EXCEEDED", "details": {"reason": "devices"}})
            if state.mode == "redirect":
                self.send_response(307)
                self.send_header("Location", state.origin + "/api/v1/unsafe-redirect")
                return self.end_headers()
            if state.logins and state.mode == "fixture-reader":
                assert data["device_id"] == DEVICE
            else:
                assert "device_id" not in data
            state.logins += 1
            state.expired = state.second_rotation = False
            return self.auth(False)
        if path == "me/presence":
            assert self.command == "PUT" and not body and cookies == [state.current_access]
            assert state.exercise_conflict and state.logins == 1
            assert query["client"] == ["windows"] and set(query) == {"client", "state"}
            state.presence.append(query["state"][0])
            return self.reply(204)
        if path == "me/recent/cleanup":
            assert self.command == "POST" and cookies == [state.current_access]
            data = json.loads(body)
            if "snapshot" in data:
                assert data == {"shelf": "in_progress", "snapshot": "a" * 64}
                return self.reply(409, {"code": "STATE_CONFLICT"})
            assert data == {"shelf": "in_progress"}
            return self.reply(200, {"count": 2, "more": False, "snapshot": "a" * 64})
        if not path.startswith(("playback/", "sync/", "me/collections/")) and "/bookmarks/" not in path and not path.endswith(("/skip-settings", "/completion")):
            assert not body
        if path == "auth/refresh":
            assert self.command == "POST" and state.expired
            if cookies == [REFRESH + "d" * 43]:
                assert state.exercise_conflict and state.parallel_covers == 4
                assert not state.second_rotation and state.cover_refreshes == 0
                state.second_rotation = True
                state.cover_refreshes += 1
            else:
                assert cookies == [REFRESH + "b" * 43] and state.rotations < state.logins
                state.rotations += 1
            return self.auth(True)
        if not state.expired:
            assert cookies == [ACCESS + "a" * 43] and (path == "me/shelf" or state.downloads)
            state.expired = True
            return self.reply(401, {"code": "UNAUTHORIZED"})
        assert cookies == [state.current_access]
        if path == "me/collections" or path.startswith("me/collections/"):
            return reading.respond(self, path, query, body)
        if path == f"items/{ITEM}/bookmarks" or path.startswith(f"items/{ITEM}/bookmarks/"):
            return reading.notes(self, path, query, body, ITEM)
        if path == "auth/logout":
            assert self.command == "POST"
            state.logouts += 1
            if state.mode == "logout-failure":
                return self.reply(503, {"code": "UNAVAILABLE"})
            return self.reply(204)
        if state.mode == "twice-expired":
            return self.reply(401, {"code": "UNAUTHORIZED"})
        if state.mode == "access-lost":
            return self.reply(403, {"code": "FORBIDDEN", "message": "private server text"})
        if path == "libraries":
            assert query == {"limit": ["100"]}
            return self.reply(200, {"items": [{"library_id": OTHER, "name": "声音书房", "availability": "online"}],
                                    "next_cursor": None})
        if state.exercise_conflict and path in ("me", "me/avatar/" + OTHER) and path not in state.badge_retries:
            state.badge_retries.add(path)
            return self.reply(503, {"code": "TEMPORARY_UNAVAILABLE"})
        if path == "me/avatar" and self.command == "DELETE":
            state.avatar_removed = True
            return self.reply(204)
        if path == "me/avatar/" + OTHER:
            return self.avatar()
        if path == "me":
            assert self.command == "GET"
            return self.reply(200, {"username": "示例读者", "administrator": False, "avatar_id": None if state.avatar_removed else OTHER,
                                    "limits": {"sync_batch": 2, "device_limit": 4, "playback_limit": 2, "download_limit": 2,
                                               "download_seconds": 300}})
        if state.native_download and path == "me/listening":
            assert query == {"days": ["30"], "time_zone": ["Asia/Shanghai"]}
            series = [{"listened_ms": m * 60000, "books": 1 if m else 0, "label": str(i)} for i, m in enumerate(
                [32, 0, 15, 27, 44, 82, 0, 14, 8, 0, 26, 52, 44, 67, 79, 0, 26, 33, 84, 0, 9, 33, 28, 56, 81, 75, 13, 0, 12, 35])]
            return self.reply(200, {"start_date": "2026-11-27", "series": series,
                "totals": {"listened_ms": sum(v["listened_ms"] for v in series), "books": 12},
                "previous": {"listened_ms": 43200000, "books": 8},
                "top": [{"title": "森林来信", "item_id": ITEM, "listened_ms": 12000000}]})
        if state.native_download and path == "me/membership-points":
            return self.reply(200, {
                "enabled": True, "balance": 158, "points_per_day": 5, "membership_status": "active",
                "membership_expires_at": "2027-04-15T00:00:00Z",
                "rewards": {"week_discount": 0, "month_discount": 10, "year_discount": 25,
                            "checkin_points": 2, "streak_bonus": 5, "listen_minutes": 30, "listen_points": 3,
                            "weekly_bonus": 5},
                "progress": {"day": "2026-12-26", "streak": 6, "checked_in": True,
                             "listening_claimed": False, "week": [1, 3, 4], "listened_ms": 2130000},
                "items": [{"kind": "checkin", "idempotency_key": OTHER, "balance_after": 158,
                           "delta": 2, "created_at": "2026-12-26T02:32:00Z"}]})
        if state.native_download and path == "me/library-home":
            assert 1 <= int(query["recent_limit"][0]) <= 13
            return self.reply(200, {"counts": {"readable_items": 68, "completed_items": 8, "in_progress_items": 3},
                                    "recently_added": [
                {"item_id": ITEM, "title": "森林来信", "cover": media.COVER_INFO, "authors": [{"name": "林舟"}],
                 "availability": "available", "duration_ms": 16000, "media_version_id": media.V},
                {"item_id": "10000000-0000-4000-8000-000000000045", "title": "山谷手记", "authors": [{"name": "许晴川"}]},
                {"item_id": "10000000-0000-4000-8000-000000000046", "title": "越过沙丘以后", "authors": [{"name": "罗青"}],
                 "cover": media.artwork(1), "duration_ms": 11017000, "availability": "available", "media_version_id": media.V},
                {"item_id": "10000000-0000-4000-8000-000000000047", "title": "来自夜空的第七封信", "authors": [{"name": "秦明月"}],
                 "cover": media.artwork(2)},
                {"item_id": "10000000-0000-4000-8000-000000000048", "title": "北岸灯塔", "authors": [{"name": "江风"}],
                 "cover": media.artwork(3)}],
                "continue_series": [
                    {"item_id": "10000000-0000-4000-8000-000000000052", "title": "远行者的地图", "authors": [{"name": "方洲"}],
                     "series_name": "群山之间", "series_volume": 2, "cover": media.artwork(1)},
                    {"item_id": "10000000-0000-4000-8000-000000000053", "title": "灯火与群星", "authors": [{"name": "夏岚"}],
                     "series_name": "极夜", "series_volume": 3, "cover": media.artwork(2)}
                ]})
        if state.native_download and path in ("me/notifications", "me/notifications/summary"):
            assert query["include_messages"] == ["true"]
            entries = [
                {"notification_id": ITEM, "kind": "message", "title": "本周新书已上架",
                 "created_at": "2026-12-26T08:00:00Z", "read_at": None},
                {"notification_id": OTHER, "feedback_id": DEVICE, "status": "resolved",
                 "created_at": "2026-12-25T10:20:00Z", "read_at": "2026-12-25T11:15:00Z"}]
            return self.reply(200, {"items": entries, "unread": 1} if path.endswith("summary") else entries)
        if path == "items/" + OTHER + "/skip-settings":
            # The shelf card still advertises audio. The new detail denies it.
            assert self.command == "GET"
            return self.reply(403, {"code": "FORBIDDEN"})
        if state.native_download and path == "me/track-favorites/" + ITEM:
            assert self.command == "GET"
            return self.reply(200, {"media_version_id": media.V, "track_ids": []})
        if path == "items/" + ITEM + "/skip-settings":
            if state.exercise_conflict and "skip" not in state.album_requests:
                state.album_requests.add("skip")
                state.album_gate.wait()
            from assist_fixture import settings
            return settings(self, body, ITEM)
        if path == "items/" + OTHER:
            return self.reply(200, {"item_id": OTHER, "title": "收藏示例", "authors": [], "narrators": [],
                                    "series": [], "availability": "available",
                                    "permissions": {"play": False, "download": False}})
        if state.downloads and ("downloads/" in path or path.endswith("/download")):
            return offline.respond(self, path, ITEM, media)
        if path == f"items/{ITEM}/completion":
            if self.command == "PUT":
                end = 2 * getattr(state, "track_ms", 8000)
                assert state.synchronized and state.synchronized[-1]["position"]["book_ms"] == end
                assert json.loads(body) == {"expected_revision": 0, "completed": True}
                assert not state.completed and self.headers.get("Idempotency-Key")
                state.completed = True
            else:
                assert self.command == "GET"
            return self.reply(200, {"item_id": ITEM, "revision": int(state.completed), "completed": state.completed})
        if path == f"items/{ITEM}/progress":
            position = state.synchronized[-1]["position"] if state.synchronized else None
            if state.fault == "moved":
                position = {"book_ms": 2600, "track_ms": 2600, "track_id": media.TRACK, "media_version_id": media.V}
            return self.reply(200, {"item_id": ITEM, "revision": state.base, "position": position})
        if path.startswith("sync/"):
            return sync.respond(self, path, body, DEVICE, ITEM, media)
        if path.startswith(("playback/", "media/")) or path == "items/" + ITEM:
            return media.respond(self, path, query, body, ITEM, DEVICE)
        if path == "me/shelf/" + ITEM:
            if self.command == "PUT":
                state.saved = True
                state.added += 1
                return self.reply(200, {"item": {"item_id": ITEM}})
            assert self.command == "DELETE" and state.saved
            state.saved = False
            return self.reply(204)
        if path == "discovery/avatars/" + OTHER:
            assert not query and self.command == "GET"
            data = media.png(3)
            self.send_response(200)
            self.send_header("Content-Type","image/png")
            self.send_header("Content-Length", str(len(data)))
            self.end_headers()
            self.wfile.write(data)
            return
        if state.exercise_conflict and path == "items" and query.get("listening") == ["not_started"] and "sort" not in query and "author_id" not in query:
            if state.cover_gate is None:
                state.cover_gate = threading.Barrier(4, timeout=4)
            return catalog.respond(self,path,query,ITEM,OTHER,media,CURSOR)
        if (state.native_download or state.library_picker) and path in ("items","discovery/entities"):
            return catalog.respond(self,path,query,ITEM,OTHER,media,CURSOR)
        if path == "discovery/entities":
            assert query["kind"] in (["authors"], ["narrators"])
            assert query["limit"] == ["24"] and query["include_total"] == ["true"]
            assert query["library_id"] == [OTHER] and query["q"] == ["林"]
            portrait = {"avatar_id": OTHER, "url": None if query["kind"] == ["authors"] else "https://external.invalid/a"}
            return self.reply(200, {"items":[{"entity_id": ITEM, "name": "林舟", "item_count": 4, "avatar": portrait}],
                                    "next_cursor": None, "current_page": 1, "total_pages": 1})
        if path == "me/continue" and query.get("limit") == ["24"]:
            assert query == {"limit": ["24"], "preview": ["true"], "include_total": ["true"]}
            return self.reply(200, {"items": [
                {"item_id": OTHER, "title": "在山海之间", "revision": 6, "position": {"book_ms": 3712000},
                 "preview": {"duration_ms": 14848000}},
                {"item_id": ITEM, "title": "森林来信", "revision": 7, "position": {"book_ms": 840000},
                 "preview": {"duration_ms": 1200000}}
            ], "current_page": 1, "total_pages": 1})
        assert self.command == "GET" and query["limit"] == (["24"] if path == "items" else ["50"])
        if path == "items":
            assert query["include_total"] == ["true"]
        if path == "me/continue":
            assert query["preview"] == ["true"]
            state.listening += 1
            recent = [
                {"item_id": "10000000-0000-4000-8000-000000000049", "title": "暮色里的驿站",
                 "position": {"book_ms": 2259000}, "preview": {"duration_ms": 4900000, "cover_url": media.artwork(1)["url"]}},
                {"item_id": "10000000-0000-4000-8000-000000000050", "title": "星光手札",
                 "position": {"book_ms": 321000}, "preview": {"duration_ms": 9700000, "cover_url": media.artwork(2)["url"]}}
            ] if state.native_download else []
            return self.reply(200, {"items": [{"item_id": OTHER, "title": "在山海之间" if state.native_download else "在听示例",
                                               "position": {"book_ms": 3712000}, "preview": {"duration_ms": 14848000,
                                                "cover_url": media.artwork(3)["url"] if state.native_download else None}}, *recent],
                                    "next_cursor": None})
        assert query["cards"] == ["true"]
        following = None
        if path == "me/shelf":
            assert query["recent"] == ["true"] and "cursor" not in query
            title, uid, saved = "收藏示例", OTHER, True
            state.shelves += 1
        else:
            assert path == "items" and query["has_audio"] == ["true"]
            if "library_id" in query and "author_id" not in query and "q" not in query:
                assert query["library_id"] == [OTHER] and query["sort"] == ["title"]
                if "cursor" in query:
                    assert query["cursor"] == [CURSOR]
                    title, uid, saved = "书库第二页", OTHER, True
                else:
                    title, uid, saved, following = "书库第一页", ITEM, False, CURSOR
            elif "author_id" in query:
                assert query["library_id"] == [OTHER] and query["author_id"] == [ITEM]
                if "sort" in query:
                    assert query["availability"] == ["available"] and query["sort"] == ["title"]
                    assert query["listening"] == ["not_started"]
                if "cursor" in query:
                    assert query["cursor"] == [CURSOR]
                    title, uid, saved = "第二本作品", OTHER, True
                else:
                    title, uid, saved, following = "第一本作品", ITEM, state.saved, CURSOR
            elif "q" in query:
                if query["sort"] == ["recent"]:
                    assert query["library_id"] == [OTHER] and query["listening"] == ["not_started"]
                    assert state.logins == 1
                else:
                    assert query["sort"] == ["relevance"]
                assert query["q"] == ["森林"]
                if "cursor" in query:
                    assert query["cursor"] == [CURSOR]
                    state.deep += 1
                    title, uid, saved = "森林回声", OTHER, True
                else:
                    title, uid, saved, following = "森林来信", ITEM, state.saved, CURSOR
            else:
                assert query["sort"] == ["title"] and "cursor" not in query
                title, uid, saved = "书库示例", ITEM, state.saved
        book = {"cover": media.COVER_INFO, "item_id": uid, "title": title, "availability": "available", "duration_ms": 16000,
                "card": {"authors": ["林舟"], "narrators": ["闻溪"], "favorite": saved,
                         "has_audio": True, "completed": False, "progress_ms": None}}
        paging = {} if path != "items" else {
            "total_pages": 2 if "q" in query or "library_id" in query else 1, "current_page": 2 if "cursor" in query else 1}
        self.reply(200, {"items": [{"item": book} if path == "me/shelf" else book],
                         "next_cursor": following, **paging})

    def handle_api(self):
        try:
            self.serve()
        except Exception:
            self.server.failed = True
            raise

    do_POST = do_GET = do_PUT = do_PATCH = do_DELETE = handle_api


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
    presence = method("reader_presence", None, ptr, num, num)
    page = method("reader_page", ptr, ptr, num, text, num)
    error = method("reader_error", text, ptr)
    item = method("page_item_id", text, ptr, num)
    favorite = method("reader_favorite", num, ptr, text, num)
    saved = method("page_favorite", num, ptr, num)
    shortcut = method("page_quick_play", num, ptr, num)
    position = method("page_progress", num, ptr, num)
    title = method("page_title", text, ptr, num)
    more = method("page_has_next", num, ptr)
    free_page = method("page_free", None, ptr)
    logout = method("reader_logout", num, ptr)
    free = method("reader_free", None, ptr)

    mini = method("reader_mini_options", c.c_uint32, ptr)
    remember = method("reader_remember_display", num, ptr, num, c.c_uint32)

    poll_identity = method("reader_poll_identity", text, ptr, c.POINTER(num))
    portrait = method("reader_account_picture", ptr, ptr)
    free_image = method("image_free", None, ptr)
    def check_identity(reader, attempt):
        wait = num()
        assert not poll_identity(reader, c.byref(wait)) and wait.value
        # A page change while /me and the avatar are in flight must keep
        # the original identity task. Its answers belong to the account.
        changed = page(reader, 1, b"", 0)
        assert changed
        free_page(changed)
        for _ in range(300):
            name = poll_identity(reader, c.byref(wait))
            if not wait.value:
                break
            time.sleep(.01)
        assert not wait.value and name.decode() == "示例读者"
        photo = portrait(reader)
        if attempt == 1:
            assert not photo
            return
        assert photo
        free_image(photo)
        panel = method("reader_panel", text, ptr, text, text, text, c.c_int64)
        data = json.loads(panel(reader,b"account",b"",b"",0))
        assert data["flags"] == 21 and data["rows"][0]["title"] == name.decode()
        upload = next(a for a in data["actions"] if a["action"] == "avatar.choose")
        preview = method("reader_avatar_preview", text, ptr, text, text, c.c_uint32)
        draft = media.png(1)
        assert json.loads(preview(reader,upload["key"].encode(),draft,len(draft)))["flags"] == 22
        current = portrait(reader)
        edited = method("reader_avatar",ptr,ptr)(reader)
        size = method("image_size",num,ptr)
        assert current and edited and size(current) != size(edited)
        free_image(current)
        free_image(edited)
        data = json.loads(panel(reader,b"account",b"",b"",0))
        remove = next(a for a in data["actions"] if a["action"] == "avatar.remove")
        assert panel(reader,b"avatar.remove",remove["key"].encode(),b"",0)
        assert poll_identity(reader,c.byref(wait)) == name and not portrait(reader)
        print("The account rail used the confirmed avatar, ignored a crop draft and cleared on removal")

    def check_discovery(reader, browse):
        grid = method("page_grid",num,ptr)
        count = method("page_len",num,ptr)
        start = method("reader_request_thumbnail", c.c_uint64, ptr, text)
        poll = method("reader_poll_thumbnail", ptr, ptr, c.c_uint64, c.POINTER(num))
        pending = num()
        picks = browse(reader,2,b"",0,4096)
        assert picks and grid(picks) and count(picks) > 5
        ids = [item(picks,i) for i in range(count(picks))]
        free_page(picks)
        tickets = []
        for book in ids:
            if t := start(reader,book):
                tickets.append((book,t))
            if len(tickets) == 4:
                break
        assert len(tickets) == 4
        for book, ticket in tickets:
            for _ in range(400):
                image = poll(reader,ticket,c.byref(pending))
                if not pending.value:
                    break
                time.sleep(.01)
            assert image, error(reader).decode()
            free_image(image)
            # A second realization on this page should be ready on first poll.
            image = poll(reader,start(reader,book),c.byref(pending))
            assert image and not pending.value
            free_image(image)
        # Simulate a rapid change of page with all four network slots
        # waiting for response headers. Do not release them until the new
        # page has made its own request.
        root = Path(os.environ["XDG_DATA_HOME"])
        held = root / "hold-covers"
        held.touch()
        old = []
        for book in ids:
            if book not in {b for b,_ in tickets} and (ticket := start(reader,book)):
                old.append(ticket)
            if len(old) == 4:
                break
        assert len(old) == 4
        for _ in range(300):
            if (root / "held-covers").exists():
                break
            time.sleep(.01)
        assert (root / "held-covers").exists()
        held.unlink()
        new = browse(reader,2,b"",0,8192)
        assert new and grid(new) and count(new) == len(ids)
        assert set(ids) == {item(new,i) for i in range(count(new))}
        token = method("page_token",c.c_uint64,ptr)
        before = token(new)
        free_page(new)
        for stale in old:
            assert not poll(reader,stale,c.byref(pending)) and not pending.value
        book = tickets[0][0]
        current = start(reader,book)
        for _ in range(250):
            image = poll(reader,current,c.byref(pending))
            if not pending.value:
                break
            time.sleep(.01)
        assert image, "new cover waited for stale downloads"
        free_image(image)
        # A refusal must remove the cached image and invalidate the
        # navigation cache. No subsequent no-store image may be persisted.
        mode = root / "cover-mode"
        mode.write_text("denied")
        thumbnail = method("reader_thumbnail", ptr, ptr, text)
        assert not thumbnail(reader,book) and "拒绝访问" in error(reader).decode()
        reloaded = browse(reader,2,b"",0,8192)
        assert before and token(reloaded) and before != token(reloaded)
        free_page(reloaded)
        mode.write_text("no-store")
        for _ in range(2):
            image = thumbnail(reader,book)
            assert image
            free_image(image)
        mode.unlink()
        assert not browse(reader,2,b"invalid",0,4096)
        assert not browse(reader,2,b"",0,4096|8192)
        print("Parallel cover loading, immediate same-page reuse, discovery isolation and stale-ticket rejection passed")

    # Two separate client lifetimes verify persistent device reuse without a password store.
    for attempt in range(2):
        reader = new()
        assert reader

        def load(section, query="", index=0):
            result = page(reader, section, query.encode(), index)
            assert result, error(reader).decode()
            try:
                assert shortcut(result, 0) == 1 and shortcut(result, 1) == 0
                assert position(result, 0) == (2500 if section == 1 else -1)
                return (item(result, 0), title(result, 0).decode(), saved(result, 0), more(result))
            finally:
                free_page(result)

        try:
            assert login(reader, origin.encode(), b"fixture-reader", b"fixture-password"), error(reader).decode()
            assert active(reader) and load(0)[2] == 1
            # A second login uses a site without the capability. Polling the
            # native ABI must not send requests there, or start playback.
            for visible in (1, 0):
                for _ in range(6):
                    presence(reader, 1, visible)
                    time.sleep(0.012)
            check_identity(reader,attempt)
            assert mini(reader) == (6 if attempt == 0 else 1)
            if attempt == 0:
                assert remember(reader, 3, 1) and remember(reader, 4, 0) and remember(reader, 5, 0)
                assert not remember(reader, 3, 2) and mini(reader) == 1
            if attempt == 1:
                assert method("reader_progress", media.Progress, ptr, num)(reader, 1).speed == 150
            assert load(1)[2] == -1
            panel = method("reader_panel", text, ptr, text, text, text, c.c_int64)
            browse = method("reader_browse", ptr, ptr, num, text, num, num)
            background = method("background_enabled",num)
            assert background() == (1 if attempt == 0 else 0)
            assert not panel(reader,b"appearance.background",b"",b"",2)
            appearance = json.loads(panel(reader,b"appearance.background",b"",b"",attempt))
            toggle = next(r for r in appearance["rows"] if r["actions"] and r["actions"][0]["action"] == "appearance.background")
            assert toggle["at"] == attempt == background()
            assert panel(reader,b"appearance.reset",b"",b"",0) and background() == attempt
            if attempt == 0 and os.environ.get("AUDNEXT_FORMAT_TEST") != "1":
                check_discovery(reader,browse)
            scoped = method("page_library", text, ptr)
            recent = method("page_recent_sort", num, ptr)
            def shortcuts():
                return [c["key"] for c in json.loads(panel(reader, b"home.links", b"", b"", 0))["actions"]]
            if attempt == 1:
                assert shortcuts() == ["stats", "favorites", "lists", "marks"]
                assert panel(reader, b"home.clear", b"", b"", 0) and not shortcuts()
                assert panel(reader, b"home.reset", b"", b"", 0) and len(shortcuts()) == 4
            if attempt == 0:
                assert shortcuts() == ["favorites", "lists", "marks", "history"]
                assert not panel(reader, b"home.add", b"stats", b"", 0)
                assert panel(reader, b"home.remove", b"history", b"", 3)
                assert not panel(reader, b"home.add", b"marks", b"", 0)
                assert panel(reader, b"home.add", b"stats", b"", 0)
                for i in [3, 2, 1]:
                    assert panel(reader, b"home.left", b"stats", b"", i)
                assert not panel(reader, b"home.remove", b"history", b"", 3)
                assert json.loads(panel(reader, b"library.select", OTHER.encode(), b"", 0))["navigate"] == "library"
                visit = method("reader_visit_panel", text, ptr, text, text, text, c.c_int64, c.c_int64)
                name = json.loads(visit(reader, b"discover.search", b"authors", "林".encode(), 0, -1))
                assert not name["previous"]
                key = name["rows"][0]["actions"][0]["key"].encode()
                works = json.loads(visit(reader, b"discover.related", key, b"", 0, 245))
                assert works["previous"] == "作者" and works["note"] == "第 1 / 2 页"
                assert works["actions"][-1]["arg"] == 1 and not works["actions"][-1]["value"]
                second = json.loads(visit(reader, b"discover.related", key, b"", 1, 119))
                assert second["actions"][-1]["label"] == "上一页" and second["rows"][0]["title"] == "第二本作品"
                assert not visit(reader, b"discover.related", ("authors/" + OTHER).encode(), b"", 1, 0)
                returned = json.loads(visit(reader, b"panel.back", b"", b"", 0, 0))
                assert returned["offset"] == 245 and returned["rows"][0]["title"] == "林舟"
                assert not visit(reader, b"panel.back", b"", b"", 0, 0)
                records = json.loads(visit(reader, b"recent", b"", b"", 0, -1))
                assert len(records["rows"]) == 2 and "全部书库" in records["note"]
                review = next(a for a in records["actions"] if a["action"] == "records.review")
                quote = visit(reader, b"records.review", review["key"].encode(), b"", 0, 80)
                assert b"a"*64 not in quote
                confirm = json.loads(quote)["rows"][0]["actions"][0]
                assert confirm["confirm"] and confirm["action"] == "records.confirm"
                for _ in range(2):
                    assert not visit(reader, b"records.confirm", confirm["key"].encode(), b"", 0, 0)
                    assert "已变化" in error(reader).decode()
                assert json.loads(visit(reader, b"panel.back", b"", b"", 0, 0))["offset"] == 80
                token = method("page_token", c.c_uint64, ptr)
                grid = method("page_grid", num, ptr)
                person_photo = method("page_portrait", num, ptr, num)
                works_page = method("reader_works", ptr, ptr, num, text, text, num, num)
                for index in (0,1):
                    p = browse(reader, 2, b"", index, 32)
                    assert p and grid(p)
                    free_page(p)
                assert not panel(reader, b"layout", b"cover.118", b"", 2)
                assert json.loads(panel(reader, b"layout", b"cover.156", b"", 2))["flags"] == 1
                assert panel(reader, b"layout", b"cover.124", b"", 2)
                first = browse(reader, 2, "林".encode(), 0, 256)
                assert not panel(reader, b"layout", b"cover.100", b"", 2)
                assert not shortcut(first, 0) and not grid(first) and person_photo(first,0)
                image = method("reader_thumbnail", ptr, ptr, text)(reader, ITEM.encode())
                assert image
                method("image_free", None, ptr)(image)
                assert not works_page(reader,256,OTHER.encode(),b"",0,5)
                assert not works_page(reader,512,ITEM.encode(),b"",0,5)
                assert first and method("page_people", num, ptr)(first) == 256 and title(first,0).decode() == "林舟"
                assert not json.loads(panel(reader, b"search.history", b"", b"", 0))["rows"][0]["actions"]
                repeated = browse(reader, 2, "林".encode(), 0, 256 | 1024)
                assert repeated and token(first) and token(first) == token(repeated)
                free_page(repeated)
                for index in (0,1):
                    child = works_page(reader,256,ITEM.encode(),b"",index,5)
                    assert child and grid(child) and title(child,0).decode() == ["第一本作品","第二本作品"][index]
                    assert method("page_people",num,ptr)(child) == 0
                    free_page(child)
                # Back within works belongs only to the active person. The
                # global catalog has a different cursor for the same query.
                narrowed = works_page(reader,256,ITEM.encode(),"第一".encode(),0,5)
                assert narrowed
                free_page(narrowed)
                assert not works_page(reader,512,ITEM.encode(),b"",1,2048 | 5)
                assert not works_page(reader,256,OTHER.encode(),b"",1,2048 | 5)
                second = works_page(reader,256,ITEM.encode(),b"",1,2048 | 5)
                assert second and title(second,0).decode() == "第二本作品"
                free_page(second)
                assert not works_page(reader,256,OTHER.encode(),b"",0,5)
                changed = browse(reader, 2, "林".encode(), 0, 512)
                assert changed and token(first) != token(changed) and not person_photo(changed,0)
                free_page(changed)
                restored = browse(reader, 2, b"", 1, 2048 | 32)
                assert restored and title(restored,0).decode() == "书库第二页"
                free_page(restored)
                assert not works_page(reader,256,ITEM.encode(),b"",0,5)
                free_page(first)
                commands = json.loads(panel(reader, b"search.history", b"", b"", 0))["rows"][0]["actions"]
                choice = json.loads(panel(reader, b"search.choose", commands[0]["key"].encode(), b"", 0))
                assert choice["navigate"] == "search" and choice["note"] == "林" and choice["value"] == 256
                assert panel(reader, b"search.remove", commands[1]["key"].encode(), b"", 0)
                assert not panel(reader, b"search.choose", commands[0]["key"].encode(), b"", 0)
                for i in [0, 1]:
                    p = browse(reader, 2, "森林".encode(), i, 64 | 17 if i == 0 else 32 | 1)
                    assert p and recent(p) and scoped(p).decode() == "声音书房", error(reader)
                    assert method("page_index", num, ptr)(p) == i
                    assert method("page_order", num, ptr)(p) == 16
                    assert method("page_counts", text, ptr)(p).decode() == f"第 {i + 1} / 2 页"
                    free_page(p)
                assert not browse(reader, 2, "森林".encode(), 1, 1)
                # Changing sort within a search cannot invalidate the cursor
                # or the original title order on the second catalog page.
                p = browse(reader, 2, b"", 1, 2048 | 32)
                assert p and title(p, 0).decode() == "书库第二页"
                assert method("page_order", num, ptr)(p) == 4
                free_page(p)
                assert panel(reader, b"library.select", b"", b"", 0)
                assert not browse(reader, 2, "森林".encode(), 1, 17)
            else:
                p = browse(reader, 2, "森林".encode(), 0, 16)
                assert p and not recent(p) and scoped(p).decode() == "全部书库"
                free_page(p)
            assert load(2)[2] == 0
            assert not favorite(reader, OTHER.encode(), 1)
            assert favorite(reader, ITEM.encode(), 1)
            assert load(2)[2] == 1
            assert favorite(reader, ITEM.encode(), 0)
            assert load(2, "森林")[3]
            assert load(2, "森林", 1)[1:] == ("森林回声", 1, 0)
            assert not page(reader, 0, b"", 1)
            assert load(2, "森林")[1] == "森林来信"
            if attempt == 0:
                media.check(method, reader, ITEM.encode(), os.environ.get("AUDNEXT_FORMAT_TEST") != "1")
            assert logout(reader) and not active(reader)
            assert not poll_identity(reader,c.byref(num())) and not portrait(reader)
            assert mini(reader) == 6 and not remember(reader, 4, 1)
            assert not page(reader, 2, b"", 0)
        finally:
            free(reader)

    # Fail closed on rejected login, a changed identity or a second 401.
    reader = new()
    try:
        begin = method("reader_begin_login", num, ptr, text, text, text, num, num, c.c_uint64)
        verify = method("reader_verify_login", num, ptr, num, text)
        prompt = method("reader_login_prompt", text, ptr)
        assert begin(reader, origin.encode(), b"challenge", b"fixture-password", 0, 0, 0) == 2
        assert b"@fixture_bot" in prompt(reader) and not active(reader)
        method("reader_cancel_login", None, ptr)(reader)
        assert not prompt(reader) and not verify(reader, 2, b"AAAA-BBBB-CCCC")
        assert begin(reader, origin.encode(), b"challenge", b"fixture-password", 0, 0, 0) == 2
        assert verify(reader, 2, b"AAAA-BBBB-CCCC") == 3 and not active(reader)
        html = prompt(reader)
        assert b'allow-scripts' in html and b'allow-same-origin' not in html
        assert b'fixture-password' not in html and b'AAAA-BBBB-CCCC' not in html and origin.encode() not in html
        assert b'synthetic</script>' not in html and b'synthetic\\u003c/script\\u003e' in html
        answer = json.dumps(dict(lot_number="test", captcha_output="synthetic",
                                 pass_token="fixture", gen_time="1700000000")).encode()
        assert not verify(reader, 3, answer) and "验证失败" in error(reader).decode()
        assert not active(reader) and not prompt(reader) and not verify(reader, 3, answer)
        print("Telegram, isolated verification setup, cancellation and rejected proof handled")
        opened = json.loads(panel(reader, b"access.open", origin.encode(), b"challenge", 0))
        ticket = opened["value"]
        proof = panel(reader, b"access.recover", b"X"*43, b"test-reset-only", ticket)
        assert b"test-reset-only" not in proof and b"X"*43 not in proof
        verify_step = json.loads(proof)
        assert verify_step["navigate"] == "verify"
        token = verify_step["actions"][0]["key"].encode()
        assert not panel(reader, b"access.verified", token, answer, ticket+1)
        done = json.loads(panel(reader, b"access.verified", token, answer, ticket))
        assert done["title"] == "密码已重置" and not active(reader)
        assert not panel(reader, b"access.verified", token, answer, ticket)
        assert panel(reader, b"access.cancel", b"", b"", ticket)
        print("Isolated recovery challenge, one-use prompt and account boundaries passed")
        opened = json.loads(panel(reader, b"access.open", origin.encode(), b"challenge", 0))
        ticket = opened["value"]
        form = next(a for r in opened["rows"] for a in r["actions"] if a["action"] == "access.prepare")
        assert form["key"] == "7"
        draft = json.dumps(dict(email="reader@example.invalid", invite="XYZA-2345-6789", telegram="ABCD-EF23-GH45")).encode()
        assert not panel(reader, b"access.prepare", b"{}", b"", ticket)
        for op, key, value, title in [(b"access.prepare", draft, b"", "注册读者账号"),
                                      (b"access.register", b"012345", b"only-a-fixture", "注册成功")]:
            data = panel(reader, op, key, value, ticket)
            assert data and all(s not in data for s in [b"only-a-fixture", b"reader@example", b"ABCD-EF23", b"XYZA-2345"])
            proof = json.loads(data)
            assert proof["navigate"] == "verify"
            nonce = proof["actions"][0]["key"].encode()
            finished = json.loads(panel(reader, b"access.verified", nonce, answer, ticket))
            assert finished["title"] == title and not active(reader)
            assert not panel(reader, b"access.verified", nonce, answer, ticket)
            if op == b"access.prepare":
                assert not panel(reader, op, key, value, ticket)
                assert panel(reader, b"access.existing", key, value, ticket)
                assert not panel(reader, b"access.register", b"12345", b"only-a-fixture", ticket)
        assert not panel(reader, b"access.register", b"012345", b"only-a-fixture", ticket)
        assert panel(reader, b"access.cancel", b"", b"", ticket)
        print("Invitation, registration mail, Telegram fields and independent human verification passed")
        for mode, message in [("bad-login", "核对账号和密码"), ("full", "设备名额"), ("redirect", "重定向")]:
            assert not login(reader, origin.encode(), mode.encode(), b"fixture-password")
            assert not active(reader) and message in error(reader).decode()
        for mode in ["wrong-user", "wrong-device", "twice-expired", "access-lost", "logout-failure"]:
            assert login(reader, origin.encode(), mode.encode(), b"fixture-password")
            result = page(reader, 0, b"", 0)
            if mode == "access-lost":
                assert not result and error(reader).decode() == "站点拒绝访问"
                assert logout(reader)
            elif mode == "logout-failure":
                assert result
                free_page(result)
                assert not logout(reader) and "未能确认" in error(reader).decode()
            else:
                assert not result and not active(reader)
                assert ("会话不匹配" if mode.startswith("wrong") else "重新登录") in error(reader).decode()
            assert not active(reader) and not page(reader, 0, b"", 0)
    finally:
        free(reader)


def start_site(folder, program, codec=None, downloads=False, assist=False, handler=Fixture):
    tls = certificate(folder)
    server = ThreadingHTTPServer(("127.0.0.1", 0), handler)
    server.socket = tls.wrap_socket(server.socket, server_side=True)
    server.origin = "https://127.0.0.1:" + str(server.server_port)
    server.logins = server.rotations = server.logouts = 0
    server.shelves = server.listening = server.deep = server.added = 0
    server.completed = False
    server.avatar_removed = False
    server.saved = server.failed = False
    server.codec = codec
    server.exercise_conflict = program.endswith(".so") and not codec and not downloads
    server.presence = []
    server.requests = 0
    server.skip = dict(item_id=ITEM, revision=0, intro_seconds=0, outro_seconds=0)
    server.skip_keys = {}
    server.native_download = downloads and not program.endswith('.so')
    server.downloads = downloads
    server.assist = assist
    server.fault = None
    sync.setup(server)
    reading.setup(server, ITEM, media)
    server.keys, server.images, server.revalidated = set(), set(), set()
    server.conditional = 0
    server.badge_retries = set()
    server.test_root = folder
    server.held_covers = 0
    server.cover_release = threading.Event()
    server.album_gate = threading.Barrier(3, timeout=4)
    server.album_requests = set()
    server.cover_gate = None
    server.parallel_covers = server.cover_refreshes = 0
    server.stall_next = False
    server.stalled, server.trickled = {}, False
    server.media_stall = folder / "held-range"
    server.resume_seek = threading.Event()
    server.retry, server.retried, server.failed_starts = {}, set(), 0
    server.details = server.ranges = server.starts = server.seeks = server.closes = 0
    thread = threading.Thread(target=server.serve_forever, daemon=True)
    thread.start()
    env = dict(os.environ, AUDNEXT_SMOKE_PORT=str(server.server_port), SSL_CERT_FILE=str(folder / "ca.pem"),
               NO_PROXY="127.0.0.1", no_proxy="127.0.0.1", XDG_DATA_HOME=str(folder))
    env.pop("SSL_CERT_DIR", None)
    env["AUDNEXT_FORMAT_TEST"] = "1" if codec else "0"
    return server, thread, env


def main(folder, program, codec=None, downloads=False, assist=False):
    server, thread, env = start_site(folder, program, codec, downloads, assist)
    try:
        if downloads:
            return offline.run(program, folder, server, env, ITEM, media)
        if program.endswith(".so"):
            subprocess.run([sys.executable, __file__, program, server.origin], env=env, check=True, timeout=45)
            expected = 7
            # After a second 401 there is no valid session to end.
            expected_logouts = 6
        else:
            # Run the real UI with a temporary per-user directory.
            env["LOCALAPPDATA" if os.name == "nt" else "HOME"] = str(folder)
            subprocess.run([program, "--site-smoke"], env=env, check=True, timeout=60)
            assert server.skip == dict(item_id=ITEM, revision=1, intro_seconds=1, outro_seconds=1)
            assert any(e["action"] == "seek" and e["position"]["book_ms"] == 9000 for e in server.synchronized)
            expected = expected_logouts = 1
        assert not server.failed and server.logins == server.rotations == expected
        assert server.logouts == expected_logouts
        assert server.presence == (["foreground", "idle"] if server.exercise_conflict else [])
        assert server.shelves and server.listening and server.deep and server.added
        assert server.details and server.ranges and server.starts == server.closes == (3 if expected == 7 and not codec else 1) and server.seeks
        assert 480 in server.images and server.renewed
        if program.endswith(".so"):
            assert server.conditional and 240 in server.images and 240 in server.revalidated
            if server.exercise_conflict:
                assert server.badge_retries == {"me", "me/avatar/" + OTHER}
                assert server.parallel_covers == 4 and server.cover_refreshes == 1
                assert server.held_covers == 4 and server.cover_release.is_set()
                assert server.album_requests == {"detail", "skip", "cover"}
                print("Old page downloads released all slots, forbidden art was evicted, and album detail, artwork and skip settings overlapped")
                print("Four concurrent 401 responses rotated the single-use credential exactly once")
                assert server.media_stall.exists() and server.resume_seek.is_set()
                assert server.trickled and len(server.stalled) == 2
                assert all(retry.is_set() for _, retry in server.stalled.values())
                print("Stalled headers and bodies retried, slowly progressing audio completed without a retry")
                assert len(server.retried) == 4 and not server.retry
                print("Playback recovered from interrupted create, renewal, ready, select and truncated byte ranges")
        sync.verify(server)
        print("Album, artwork, PCM, seek and playback session cleanup passed")
        print("HTTPS login, rotation, favorites, listening, Unicode search, cursor paging and logout passed")
    finally:
        server.shutdown()
        server.server_close()
        thread.join()


if __name__ == "__main__":
    if len(sys.argv) == 3 and sys.argv[2] not in ("--downloads", "--assist"):
        smoke_library(sys.argv[1], sys.argv[2])
    else:
        with tempfile.TemporaryDirectory() as root:
            main(Path(root), str(Path(sys.argv[1]).resolve()),
                 downloads="--downloads" in sys.argv or "--assist" in sys.argv, assist="--assist" in sys.argv)
