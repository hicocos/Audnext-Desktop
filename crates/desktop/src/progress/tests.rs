use super::*;
use crate::playback::{Timeline, Track};
use audnext_site::media::Point;
use rusqlite::Connection;

fn fixture() -> (Timeline, Lease) {
    let timeline = Timeline::new(
        11,
        500_000,
        vec![
            Track {
                id: 10,
                offset_ms: 0,
                duration_ms: 10_000,
            },
            Track {
                id: 20,
                offset_ms: 10_000,
                duration_ms: 490_000,
            },
        ],
    )
    .unwrap();
    let lease = Lease {
        branch_id: Uuid::new_v4(),
        session_id: Uuid::new_v4(),
        initial_base_revision: 7,
        branch_mode: "progress".into(),
        start_position: Point {
            book_ms: 0,
            track_ms: 0,
            track_id: Uuid::from_u128(10),
            media_version_id: Uuid::from_u128(11),
        },
        media_version_id: Uuid::from_u128(11),
        item_id: Uuid::from_u128(12),
        device_id: Uuid::from_u128(13),
        sync_deadline_at: "2090-01-01T00:00:00Z".into(),
        state: "active".into(),
        track_selection: true,
        active_until: "2090-01-01T00:00:00Z".into(),
    };
    (timeline, lease)
}

fn journal(store: &Store, lease: &Lease, t: &Timeline) -> Journal {
    let (tx, _rx) = mpsc::channel();
    Journal::open(
        Log {
            store: store.clone(),
            tx,
            enabled: true,
            completion_revision: Some(3),
        },
        lease,
        t,
        48_000,
    )
    .unwrap()
}
fn receipt(batch: &store::Batch) -> Value {
    let b = parse(&batch.body).unwrap();
    let entries = b["events"].as_array().unwrap();
    json!({"batch_id":b["batch_id"],"base_revision":b["base_revision"],"branch_id":b["branch_id"],"durable":true,
        "request_sha256":store::hex(batch.body.as_bytes()),"outcome":"applied","next_base_revision":8,
        "event_ids":entries.iter().map(|e|&e["event_id"]).collect::<Vec<_>>(),
        "accepted_through_sequence":entries.last().unwrap()["sequence"]})
}

#[test]
fn output_clock_counts_speed_but_never_pause_or_seek() {
    let (t, lease) = fixture();
    let store = Store::new(Connection::open_in_memory().unwrap()).unwrap();
    let mut j = journal(&store, &lease, &t);
    for (action, at, rendered) in [
        (Action::Checkpoint, 20_000, 480_000),
        (Action::Pause, 22_000, 672_000),
        (Action::Seek(150_000), 22_000, 672_000),
        (Action::Resume, 150_000, 672_000),
        (Action::Stop, 151_500, 720_000),
    ] {
        j.mark(
            &t,
            Mark {
                at,
                rendered,
                action,
            },
        )
        .unwrap();
    }
    let b = store.branches().unwrap().remove(0);
    let batch = store.batch(&b, 100).unwrap().unwrap();
    let raw = parse(&batch.body).unwrap();
    let events = raw["events"].as_array().unwrap();
    let heard: Vec<_> = events
        .iter()
        .filter_map(|e| e["listened_ms"].as_i64())
        .collect();
    assert_eq!(heard, [10000, 4000, 1000]);
    assert_eq!(events[1]["position"]["track_ms"], 10000);
    assert_eq!(events[6]["interval_start"]["book_ms"], 150000);
    for (i, e) in events.iter().enumerate() {
        assert_eq!(e["sequence"], i + 1);
        if i > 0 && e["action"] == "listen" {
            assert_eq!(e["interval_start"], events[i - 1]["position"]);
        }
    }
}

#[test]
fn rejected_receipts_never_advance_or_drop_unacknowledged_events() {
    let (t, lease) = fixture();
    let store = Store::new(Connection::open_in_memory().unwrap()).unwrap();
    let mut j = journal(&store, &lease, &t);
    j.mark(
        &t,
        Mark {
            at: 2100,
            rendered: 100800,
            action: Action::Stop,
        },
    )
    .unwrap();
    let b = store.branches().unwrap().remove(0);
    let batch = store.batch(&b, 2).unwrap().unwrap();
    let valid = receipt(&batch);
    for (key, bad) in [
        ("durable", json!(false)),
        ("branch_id", json!(Uuid::new_v4())),
        ("batch_id", json!(Uuid::new_v4())),
        ("request_sha256", json!("incorrect")),
        ("event_ids", json!([])),
        ("base_revision", json!(8)),
        ("accepted_through_sequence", json!(999)),
        ("next_base_revision", Value::Null),
        ("next_base_revision", json!(27)),
        ("conflict_id", json!(Uuid::new_v4())),
        ("outcome", json!("unknown")),
    ] {
        let mut r = valid.clone();
        r[key] = bad;
        assert!(store.accept(&batch, &r).is_err());
        assert_eq!(store.batch(&b, 100).unwrap().unwrap().body, batch.body);
    }
    store.accept(&batch, &valid).unwrap();
    let next = store.batch(&b, 2).unwrap().unwrap();
    let v = parse(&next.body).unwrap();
    assert_eq!(v["base_revision"], 8);
    assert_eq!(v["events"][0]["sequence"], 3);
    assert_eq!(v["events"][0]["action"], "stop");
}

#[test]
fn restart_keeps_exact_body_and_partitions_device_account_and_origin() {
    let dir = std::env::temp_dir().join(format!("audnext-test-{}", Uuid::new_v4()));
    let (t, l) = fixture();
    let identity = ("https://one.invalid", Uuid::from_u128(9), l.device_id);
    let first = {
        let s = Store::open(&dir, identity).unwrap();
        s.set_speed(175).unwrap();
        let mut j = journal(&s, &l, &t);
        j.mark(
            &t,
            Mark {
                at: 5000,
                rendered: 240000,
                action: Action::Pause,
            },
        )
        .unwrap();
        let b = s.branches().unwrap().remove(0);
        let pending = s.batch(&b, 1).unwrap().unwrap();
        assert!(!pending.recovery);
        pending.body
    };
    for other in [
        ("https://other.invalid", identity.1, identity.2),
        (identity.0, Uuid::new_v4(), identity.2),
        (identity.0, identity.1, Uuid::new_v4()),
    ] {
        let s = Store::open(&dir, other).unwrap();
        assert_eq!(s.speed(), Ok(100));
        assert!(s.branches().unwrap().is_empty());
    }
    {
        let s = Store::open(&dir, identity).unwrap();
        assert_eq!(s.speed(), Ok(175));
        let b = s.branches().unwrap().remove(0);
        let next = s.batch(&b, 5).unwrap().unwrap();
        assert!(next.recovery);
        assert_eq!(next.body, first);
        s.report(&b.key, sync::ARCHIVED);
        assert!(s.branches().unwrap().is_empty());
        assert_eq!(
            s.0.lock()
                .unwrap()
                .query_row("SELECT body FROM branches", [], |r| r.get::<_, String>(0))
                .unwrap(),
            first
        );
    }
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn completion_is_bound_to_a_durable_whole_book_end_and_superseded_by_replay() {
    let (t, lease) = fixture();
    let store = Store::new(Connection::open_in_memory().unwrap()).unwrap();
    let mut book = journal(&store, &lease, &t);
    book.mark(
        &t,
        Mark {
            at: 500_000,
            rendered: 48_000,
            action: Action::Complete,
        },
    )
    .unwrap();
    let pending = || {
        store
            .0
            .lock()
            .unwrap()
            .query_row(
                "SELECT count(*) FROM pending_finishes WHERE revision=3",
                [],
                |r| r.get::<_, i64>(0),
            )
            .unwrap()
    };
    assert_eq!(pending(), 1);
    let b = store.branches().unwrap().remove(0);
    let batch = store.batch(&b, 24).unwrap().unwrap();
    let report = receipt(&batch);
    assert!(store.eligible_finishes().unwrap().is_empty());
    store.accept(&batch, &report).unwrap();
    assert_eq!(store.eligible_finishes().unwrap().len(), 1);
    let next = Lease {
        branch_id: Uuid::new_v4(),
        ..lease
    };
    let mut resumed = journal(&store, &next, &t);
    resumed
        .mark(
            &t,
            Mark {
                at: 10_000,
                rendered: 48_000,
                action: Action::Stop,
            },
        )
        .unwrap();
    assert_eq!(pending(), 0);
    let manual = Lease {
        branch_id: Uuid::new_v4(),
        ..next
    };
    let mut ended = journal(&store, &manual, &t);
    ended
        .mark(
            &t,
            Mark {
                at: 500_000,
                rendered: 48_000,
                action: Action::Stop,
            },
        )
        .unwrap();
    assert_eq!(pending(), 0);
}

#[test]
fn resume_only_the_latest_eligible_position_even_after_a_rewind() {
    let (t, mut lease) = fixture();
    let store = Store::new(Connection::open_in_memory().unwrap()).unwrap();
    let last = |item| {
        store
            .pending_start(item, &t)
            .map(|v| v.map(|(p, _)| p.book_ms))
    };
    let item = lease.item_id;
    let stop = |lease: &Lease, at| {
        journal(&store, lease, &t)
            .mark(
                &t,
                Mark {
                    action: Action::Stop,
                    at,
                    rendered: 12000,
                },
            )
            .unwrap();
    };
    stop(&lease, 52000);
    assert_eq!(last(item), Ok(Some(52000)));
    assert_eq!(last(Uuid::new_v4()), Ok(None));
    let other = Timeline::new(
        15,
        500_000,
        vec![Track {
            id: 20,
            offset_ms: 0,
            duration_ms: 500_000,
        }],
    )
    .unwrap();
    assert!(store.pending_start(item, &other).unwrap().is_none());
    lease.branch_id = Uuid::new_v4();
    stop(&lease, 1000);
    assert_eq!(last(item), Ok(Some(1000)));
    let update = |sql| {
        store
            .0
            .lock()
            .unwrap()
            .execute(sql, [lease.branch_id.to_string()])
            .unwrap()
    };
    update("UPDATE branches SET blocked=1 WHERE branch=?");
    assert_eq!(last(item), Ok(None));
    update("UPDATE branches SET blocked=0,mode='history_only' WHERE branch=?");
    assert_eq!(last(item), Ok(None));
    update("UPDATE branches SET mode='progress', conflict='pending' WHERE branch=?");
    assert!(last(item).is_err());
    update("UPDATE branches SET conflict=NULL WHERE branch=?");
    let b = store.branches().unwrap().pop().unwrap();
    let batch = store.batch(&b, 100).unwrap().unwrap();
    store.accept(&batch, &receipt(&batch)).unwrap();
    assert_eq!(last(item), Ok(None));
}
