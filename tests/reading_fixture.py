"""Named reading lists and mixed editions for the isolated HTTPS window tour."""
import json
from uuid import UUID
import catalog_fixture as catalog

MIX = catalog.identity(701)
NIGHT = catalog.identity(702)
LATER = catalog.identity(703)
EMPTY = catalog.identity(704)
SERIES = catalog.identity(705)
ORIGINAL = catalog.identity(720)
MISSING = catalog.identity(721)


def setup(server, first, media):
    def book(index):
        title, _, _, image, _ = catalog.BOOKS[index]
        preview = dict(playable=True, duration_ms=(6245+index*1477)*1000 if index else 16000)
        if image is not None:
            preview["cover_url"] = (media.artwork(image) if image else media.COVER_INFO)["url"]
        return dict(item_id=catalog.identity(index) if index else first, title=title, preview=preview)

    def track(index, valid=True):
        original = ORIGINAL if index == 0 else media.TRACK2
        resolved = dict(media.LAYOUT["tracks"][index], ordinal=index+1, label=["初遇", "归来"][index])
        if not valid:
            resolved.update(track_id=MISSING, label="旧版番外")
        entry = book(0)
        entry["preview"].update(duration_ms=8000, playable=valid)
        entry.update(track=resolved, source_track_id=original if valid else MISSING,
                     track_current=valid, media_version_id=media.V)
        return entry

    server.list_entries = {b["item_id"]: b for b in map(book, range(len(catalog.BOOKS)))}
    server.list_entries.update({media.TRACK: track(0), ORIGINAL: track(0), media.TRACK2: track(1), MISSING: track(0, False)})
    server.list_calls = []
    server.list_edits = []
    server.legacy_list = dict(collection_id=catalog.identity(747), name="旧站书单",revision=1,items=[])
    server.library_picker = False
    server.bookmark = dict(item_id=first, bookmark_id=catalog.identity(781), revision=1,
                           position=dict(media_version_id=media.V, track_id=media.TRACK, book_ms=6000, track_ms=6000),
                           note="同步前的笔记", updated_at="2026-12-21T04:21:00Z")
    server.reading_lists = {
        MIX: ("周末去海边", [book(5), track(0), track(1), book(1), book(14), book(9)]),
        NIGHT: ("夜读 · 写给星空", [book(4), book(17), book(2)]),
        LATER: ("清晨的通勤路", [book(0), book(6), book(11), book(7)]),
        EMPTY: ("稍后再听", []),
        SERIES: ("重听的片段", [track(0), track(0, False)]),
    }
    server.reading_lists = {i: dict(collection_id=i, name=name, revision=3, items=items)
                            for i, (name, items) in server.reading_lists.items()}


def notes(h, path, query, raw, item):
    mark = h.server.bookmark
    if h.command == "GET":
        assert path == f"items/{item}/bookmarks" and query == {"limit": ["50"]}
        return h.reply(200, {"items": [mark] if mark else [], "next_cursor": None})
    assert h.command == "PATCH" and path.endswith("/" + mark["bookmark_id"])
    assert json.loads(raw) == {"expected_revision": 1, "note": "我的本机备注"}
    mark.update(note="来自另一台设备", revision=2)
    return h.reply(409, {"code": "REVISION_MISMATCH"})


def respond(h, path, query, raw):
    state = h.server
    data = state.reading_lists
    op = h.command
    state.list_calls.append(op)
    if state.fault == "disabled":
        row = state.legacy_list
        if op == "GET":
            assert "include_tracks" not in query
            return h.reply(200, {"items": [row, dict(collection_id=str(UUID(int=0)), revision=0, name=None, items=[])]})
        assert op == "PUT" and path.endswith(row["collection_id"]) and UUID(h.headers["Idempotency-Key"]).int
        body = json.loads(raw)
        assert set(body) == {"name","expected_revision","item_ids","base_item_ids"}
        assert body["expected_revision"] == row["revision"] and body["base_item_ids"] == []
        row["items"] = [state.list_entries[i] for i in body["item_ids"]]
        row["revision"] += 1
        return h.reply(200, row)
    if op == "GET":
        assert query["named_only"] == query["preview"] == ["true"]
        assert query["include_tracks"] == ["true"]
        single = query.get("collection_id")
        rows = [row for i, row in data.items() if not single or i == single[0]]
        if not single:
            rows.append(dict(collection_id=str(UUID(int=0)), revision=0, name=None, items=[]))
        return h.reply(200, {"items": rows})

    key = path.split("/")[-1]
    assert UUID(key).int
    existing = data.get(key)
    if op == "DELETE":
        assert existing and query == {"expected_revision": [str(existing["revision"])], "include_tracks": ["true"]}
        del data[key]
        return h.reply(204)
    assert op == "PUT" and UUID(h.headers["Idempotency-Key"]).int
    body = json.loads(raw)
    assert body["expected_revision"] == (existing["revision"] if existing else 0)
    old = [] if existing is None else existing["items"]

    def original(e):
        return e.get("source_track_id", e["item_id"])

    def ref(e):
        return e.get("track_id", e["item_id"])

    # The server edits selected slots, which need not be contiguous. It
    # regroups episodes by first appearance and sorts them by album ordinal.
    def groups(entries):
        by_album = {}
        for entry in entries:
            group = (entry["item_id"], "source_track_id" in entry)
            by_album.setdefault(group, []).append(entry)
        return [sorted(g, key=lambda e: e.get("track", {}).get("ordinal", 0))
                for g in by_album.values()]

    if "group_moves" in body:
        assert existing and set(body) == {"name", "group_moves", "expected_revision"}
        ordered = groups(old)
        for move in body["group_moves"]:
            assert set(move) == {"entry", "anchor", "after"}
            moving = ordered.pop([original(g[0]) for g in ordered].index(ref(move["entry"])))
            at = [original(g[0]) for g in ordered].index(ref(move["anchor"]))
            ordered.insert(at + int(move["after"]), moving)
    else:
        assert set(body) == {"name", "base_entries", "entries", "expected_revision"}
        base = [ref(e) for e in body["base_entries"]]
        assert [original(e) for e in old if original(e) in base] == base
        touched = set(base) | {ref(e) for e in body["entries"]}
        replacements = iter(state.list_entries[ref(e)] for e in body["entries"])
        slots = [next(replacements, None) if original(e) in touched else e for e in old]
        ordered = groups([e for e in slots if e is not None] + list(replacements))
    items = [entry for group in ordered for entry in group]
    assert len({original(e) for e in items}) == len(items)
    state.list_edits.append(body)
    data[key] = dict(collection_id=key, revision=body["expected_revision"]+1, name=body["name"], items=items)
    return h.reply(200, data[key])


def check(panel, send, reader, state, album):
    def act(view, op, row=None, value=None, arg=None):
        scope = view["rows"][row] if row is not None else view
        cmd = next(c for c in scope["actions"] if c["action"] == op and (arg is None or c["arg"] == arg))
        return panel(op, cmd["key"], cmd["arg"], value if value is not None else cmd["value"])

    root = panel("lists")
    assert root["reading"]["kind"] == "lists" and len(root["rows"]) == 5
    calls = len(state.list_calls)
    stale_filter = next(c for c in root["actions"] if c["action"] == "list.filter")
    match = act(root, "list.search", value="初遇")
    assert len(match["rows"]) == 2
    assert not send(reader, b"list.filter", stale_filter["key"].encode(), b"", 1)
    pinned = act(match, "list.pin", 0)
    one = act(pinned, "list.filter", arg=1)
    assert len(one["rows"]) == 1 and one["rows"][0]["paper"]["badge"] == "置顶"
    assert len(state.list_calls) == calls
    bad = panel("list.view", SERIES)
    assert bad["rows"][1]["paper"]["warning"] and not any(c["action"] == "order.start" for c in bad["rows"][1]["actions"])
    detail = panel("list.view", MIX)
    old = next(c for c in detail["rows"][1]["actions"] if c["action"] == "list.remove")
    hidden = state.reading_lists[MIX]["items"].pop(0)
    before = state.list_calls.count("PUT")
    assert not send(reader, b"list.remove", old["key"].encode(), b"", old["arg"])
    assert state.list_calls.count("PUT") == before
    state.reading_lists[MIX]["items"].insert(0, hidden)
    end = act(detail, "list.last", 2)
    move, = state.list_edits[-1]["group_moves"]
    assert move["entry"]["track_id"] == ORIGINAL and move["after"]
    assert [r["info"].split()[0] for r in end["rows"][-2:]] == ["初遇", "归来"]
    assert not send(reader, b"list.remove", old["key"].encode(), b"", old["arg"])
    first = act(end, "list.first", 4)
    assert first["rows"][0]["title"] == "森林来信"
    moved = act(first, "list.down", 0)
    left, right = state.list_edits[-1]["base_entries"]
    assert left["track_id"] == ORIGINAL and state.list_edits[-1]["entries"] == [right, left]
    assert moved["rows"][0]["title"] == "北岸灯塔"
    assert [r["info"].split()[0] for r in moved["rows"][1:3]] == ["初遇", "归来"]
    moved = act(moved, "list.move", 0, "3")
    assert moved["rows"][2]["title"] == "北岸灯塔"
    moved = act(moved, "list.move", 2, "2")
    assert moved["rows"][0]["title"] == "北岸灯塔"
    pick = panel("list.pick", album)
    found = act(pick, "list.find", value="1-2")
    selected = act(found, "list.match")
    assert [r["flags"] for r in selected["rows"]] == [1, 1]
    review = act(selected, "list.selected", arg=1)
    index = act(review, "list.choose")
    assert next(r for r in index["rows"] if r["key"] == MIX)["paper"]["badge"] == "已加入"
    created = act(index, "list.create", value="选择的两集")
    renamed = act(created, "list.rename", value="两集短篇")
    assert renamed["title"] == "两集短篇" and len(renamed["rows"]) == 2
    fewer = act(renamed, "list.remove", 0)
    assert len(fewer["rows"]) == 1
    assert len(act(fewer, "list.delete")["rows"]) == 5
    state.library_picker = True
    try:
        empty = panel("list.view", EMPTY)
        add = act(empty, "list.catalog")
        chosen = act(add, "list.catalog.toggle", 0)
        second = act(chosen, "list.catalog.next")
        chosen = act(second, "list.catalog.toggle", 0)
        found = act(chosen, "list.catalog.search", value="林舟")
        review = act(found, "list.catalog.review")
        assert [r["title"] for r in review["rows"]] == ["森林来信", "雪夜旅人"]
        result = act(review, "list.catalog.save")
        assert [r["title"] for r in result["rows"]] == ["森林来信", "雪夜旅人"]
    finally:
        state.library_picker = False
    details = state.details
    marks = panel("marks")
    changed = act(marks, "marks.edit", 0, value="我的本机备注")
    assert changed["rows"][0]["paper"]["badge"] == "需核对"
    pending = act(panel("notebook"), "notebook.status", arg=2)
    comparison = act(pending, "notebook.review", 0)
    assert [r["detail"] for r in comparison["rows"]] == ["我的本机备注", "来自另一台设备"]
    both = next(c for c in comparison["actions"] if c["action"] == "notebook.marks.both")
    assert both["confirm"]
    state.bookmark.update(note="刚刚又有改动", revision=3)
    assert not send(reader, both["action"].encode(), both["key"].encode(), both["value"].encode(), 0)
    again = act(pending, "notebook.review", 0)
    assert again["rows"][1]["detail"] == "刚刚又有改动"
    resolved = act(again, "notebook.marks.server", 1)
    assert not resolved["rows"]
    assert act(resolved, "notebook.status", arg=0)["rows"][0]["detail"] == "刚刚又有改动"
    state.bookmark = None
    assert not panel("marks")["rows"]
    state.details = details
    print("Verified bookmark comparison and rejection of a conflicting second remote edit")
    print("Verified list index, mixed editions, stale edits, grouped moves, episode selection and cross-page additions")
