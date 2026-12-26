"""Independent protocol verifier. Exercise actual output time, durable receipts and retries."""
import hashlib
import json
import uuid

BRANCH = "00000000-0000-4000-8000-000000000105"
CONFLICT = "00000000-0000-4000-8000-000000000106"


def setup(server):
    server.synchronized = []
    server.receipts = {}
    server.lookups = 0
    server.base = 7
    server.conflict = None
    server.resolved = None
    server.lost = False


def respond(h, path, body, device, item, media):
    state = h.server
    if path == "me":
        assert h.command == "GET"
        return h.reply(200, {"limits": {"sync_batch": 2}})
    if path.startswith("sync/batches/"):
        assert h.command == "GET"
        state.lookups += 1
        key = path.rsplit("/", 1)[1]
        if key not in state.receipts:
            return h.reply(404, {"code": "NOT_FOUND"})
        return h.reply(200, state.receipts[key])
    if path == "sync/conflicts":
        assert h.command == "GET" and "state=pending" in h.path and "limit=24" in h.path
        return h.reply(200, {"items": [state.conflict] if state.conflict and not state.resolved else [],
                             "next_cursor": None})
    if path == "sync/conflicts/" + CONFLICT:
        assert h.command == "GET" and state.conflict
        return h.reply(200, state.conflict)
    if path == "sync/conflicts/" + CONFLICT + "/resolve":
        assert h.command == "POST" and state.conflict and not state.resolved
        assert uuid.UUID(h.headers["Idempotency-Key"]).version == 4
        data = json.loads(body)
        assert data["expected_revision"] == 10 and data["expected_media_version_id"] == media.V
        assert data["choice"] in ("branch", "current")
        state.resolved = data["choice"]
        state.base = 11
        result = {"conflict_id": CONFLICT, "state": "resolved", "choice": state.resolved,
                  "next_base_revision": 11, "branch_mode": "history_only" if state.resolved == "current" else "progress"}
        state.conflict.update({"resolution": result, "state": "resolved"})
        return h.reply(200, result)
    assert h.command == "POST" and path == "sync/batches"
    data = json.loads(body)
    key = data["batch_id"]
    assert str(uuid.UUID(key)) == key and key not in state.receipts
    branch = state.branch if state.downloads else BRANCH
    offset = state.branch_start if state.downloads else 0
    assert data["branch_id"] == branch and data["base_revision"] == state.base
    events = data["events"]
    assert 1 <= len(events) <= 2
    for event in events:
        assert event["session_id"] == media.SESSION and event["item_id"] == item
        assert event["device_id"] == device and event["media_version_id"] == media.V
        assert event["sequence"] == len(state.synchronized) - offset + 1
        assert uuid.UUID(event["event_id"]).version == 4
        assert not any(e["event_id"] == event["event_id"] for e in state.synchronized)
        assert event["client_at"].endswith("Z")
        p = event["position"]
        assert p["media_version_id"] == media.V
        assert p["track_id"] == (media.TRACK2 if p["book_ms"] >= 8000 else media.TRACK)
        assert p["track_ms"] == p["book_ms"] - (8000 if p["track_id"] == media.TRACK2 else 0)
        if event["action"] == "listen":
            start = state.synchronized[-1]["position"] if len(state.synchronized) > offset else state.start_position
            assert event["interval_start"] == start and start["book_ms"] < p["book_ms"]
            assert 1 <= event["listened_ms"] <= 120000
        else:
            assert event["action"] in ("play", "pause", "seek", "stop")
            assert "interval_start" not in event and "listened_ms" not in event
        state.synchronized.append(event)
    canonical = json.dumps(data, sort_keys=True, separators=(",", ":"), ensure_ascii=False).encode()
    assert body == canonical
    receipt = {"branch_id": branch, "base_revision": state.base, "batch_id": key, "durable": True,
               "accepted_through_sequence": events[-1]["sequence"], "event_ids": [e["event_id"] for e in events],
               "request_sha256": hashlib.sha256(canonical).hexdigest()}
    if state.exercise_conflict and not state.conflict:
        state.conflict = {"branch_id": BRANCH, "conflict_id": CONFLICT, "item_id": item,
                          "branch_position": events[-1]["position"], "state": "pending", "resolution": None,
                          "current_media_version_id": media.V, "current": {"item_id": item, "revision": 10,
                          "position": {**state.start_position, "track_ms": 2000, "book_ms": 2000}}}
        receipt.update(outcome="conflict_pending", next_base_revision=None, conflict_id=CONFLICT)
    else:
        assert not state.conflict or state.resolved
        if state.resolved != "current":
            state.base += 1
        receipt.update(outcome="history_only" if state.resolved == "current" else "applied", next_base_revision=state.base)
    state.receipts[key] = receipt
    if state.exercise_conflict and not state.lost:
        state.lost = True
        return h.reply(503, {"code": "UNAVAILABLE"})
    h.reply(200, receipt)


def verify(server):
    events = server.synchronized
    actions = {event["action"] for event in events}
    assert {"play", "listen", "pause", "seek", "stop"}.issubset(actions), actions
    assert events[-1]["action"] == "stop"
    if server.exercise_conflict:
        assert server.lookups and server.resolved == "current"
    intervals = [e for e in events if e["action"] == "listen"]
    heard = sum(e["listened_ms"] for e in intervals)
    delta = sum(e["position"]["book_ms"] - e["interval_start"]["book_ms"] for e in intervals)
    assert 0 < heard < 8000 and delta < 10000, "seeks or paused frames counted"
    print(f"Verified {len(events)} ordered events, {heard} ms of output, {delta} ms of media")
