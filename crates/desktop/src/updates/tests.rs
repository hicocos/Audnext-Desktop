use super::*;
use ring::digest::{SHA256, digest};
use serde_json::json;
use uuid::Uuid;

struct Temp(PathBuf);
impl Temp {
    fn create() -> Self {
        let path = std::env::temp_dir().join(format!("audnext-update-{}", Uuid::new_v4()));
        fs::create_dir_all(&path).unwrap();
        Self(path)
    }
}

impl Drop for Temp {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn release(tag: &str) -> Release {
    let hash: String = digest(&SHA256, b"abcd")
        .as_ref()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    let packages: Vec<_> = ["portable", "setup", "mac"]
        .into_iter()
        .map(|kind| json!({"tag":tag, "kind":kind, "size":4, "sha256":hash}))
        .collect();
    serde_json::from_value(json!({"tag":tag, "notes":"测试", "packages":packages})).unwrap()
}

fn example(root: &Path, kind: Kind) -> Updates {
    let view = Snapshot::new(kind);
    let mut task = Updates {
        root: root.into(),
        cache: Cache {
            checked: now(),
            release: Some(release("v99.0")),
            ..Default::default()
        },
        published: Arc::new(Mutex::new(view.clone())),
        view,
        live: true,
    };
    task.refresh();
    task.publish();
    task
}

async fn click(task: &mut Updates, operation: u32) {
    let (_tx, rx) = watch::channel(0);
    task.action(
        Command {
            operation,
            revision: task.view.revision,
        },
        rx,
    )
    .await;
}

#[test]
fn fresh_checks_failures_older_installations_and_clock_changes() {
    let t = now();
    let mut state = Cache::default();
    assert!(state.due(t));
    state.attempted = t;
    assert!(!state.due(t + INTERVAL - 1));
    assert!(state.due(t + INTERVAL) && state.due(t - 1));
    state.checked = t + 100;
    assert!(!state.due(t + INTERVAL));
    state.release = Some(release(CURRENT));
    assert!(!state.remind(t + 101) && state.available().is_none());
    state.release = Some(release("v99.0"));
    assert!(state.remind(t + 101));
    state.later_tag = "v99.0".into();
    state.later_at = t + 101;
    assert!(!state.remind(t + 105));
    state.release = Some(release("v99.1"));
    assert!(state.remind(t + 105));
    state.checked = t + 101 + LATER - 1;
    state.later_tag = "v99.1".into();
    assert!(!state.remind(t + 100 + LATER));
    assert!(state.remind(t + 101 + LATER));
    assert!(!state.remind(t + 101 + LATER + INTERVAL));
}

#[tokio::test]
async fn device_choices_survive_restart_and_stale_clicks_are_ignored() {
    let dir = Temp::create();
    let mut task = example(&dir.0, Kind::Portable);
    assert!(task.view.alternate && !task.view.installed);
    let old = task.view.revision;
    click(&mut task, SWITCH).await;
    assert_eq!(task.view.kind, Kind::Setup);
    let (_tx, rx) = watch::channel(0);
    task.action(
        Command {
            operation: DISABLE,
            revision: old,
        },
        rx,
    )
    .await;
    assert!(task.view.automatic);
    click(&mut task, SNOOZE).await;
    assert!(!Cache::read(&dir.0).remind(now()));
    click(&mut task, DISABLE).await;
    let saved = Cache::read(&dir.0);
    assert!(saved.disabled && !saved.due(now() + INTERVAL + 1));
    click(&mut task, ENABLE).await;
    assert!(!Cache::read(&dir.0).disabled);
    for kind in [Kind::Setup, Kind::Mac] {
        let task = example(&dir.0, kind);
        assert!(!task.view.alternate && task.view.kind == kind);
    }
}

#[tokio::test]
async fn rehash_before_open_rejects_same_length_replacement() {
    let dir = Temp::create();
    for kind in [Kind::Setup, Kind::Portable, Kind::Mac] {
        let mut task = example(&dir.0, kind);
        let package = task.selected().unwrap().clone();
        let path = dir.0.join(package.filename());
        fs::write(&path, b"abcd").unwrap();
        task.refresh();
        assert!(task.view.phase == Phase::Ready);
        click(&mut task, OPEN).await;
        assert_eq!(task.published.lock().unwrap().file, path.to_str().unwrap());
        assert!(task.view.file.is_empty());
        assert!(task.published.lock().unwrap().opened.take().is_some());
        fs::write(&path, b"abce").unwrap();
        click(&mut task, OPEN).await;
        assert!(!path.exists());
        assert!(task.view.phase == Phase::Idle && task.view.error.contains("校验失败"));
        assert!(task.published.lock().unwrap().file.is_empty());
        task.cache.release = Some(release("v99.1"));
        assert_eq!(task.confirm_source(&package).await.unwrap_err(), CHANGED);
    }
}

#[tokio::test]
async fn cancelled_download_cannot_publish_a_path() {
    let dir = Temp::create();
    let mut task = example(&dir.0, Kind::Setup);
    let (tx, rx) = watch::channel(0);
    tx.send(1).unwrap();
    task.action(
        Command {
            operation: DOWNLOAD,
            revision: task.view.revision,
        },
        rx,
    )
    .await;
    assert!(task.view.phase == Phase::Idle && task.view.file.is_empty());
    assert!(fs::read_dir(&dir.0).unwrap().next().is_none());
}

#[test]
fn malformed_cache_and_file_cleanup_are_scoped_to_our_own_assets() {
    let dir = Temp::create();
    let mut task = example(&dir.0, Kind::Setup);
    task.cache.disabled = true;
    task.cache.release = Some(release("../../tmp"));
    task.cache.write(&dir.0).unwrap();
    let state = Cache::read(&dir.0);
    assert!(state.disabled && state.release.is_none());
    let old = "Audnext-Desktop-0.1-Windows-x64-Setup.exe";
    let keep = [
        "notes.txt",
        "personal.part",
        "Audnext-Desktop-0.1-other.exe",
        "Audnext-Desktop-99.0-macOS-arm64.zip",
    ];
    for f in keep.into_iter().chain([old]) {
        fs::write(dir.0.join(f), b"old").unwrap();
    }
    files::cleanup(&dir.0, CURRENT);
    assert!(!dir.0.join(old).exists());
    assert!(keep.iter().all(|f| dir.0.join(f).exists()));
}

#[tokio::test]
#[ignore = "downloads the public assets, without launching any file"]
async fn verify_published_artifacts() {
    let dir = Temp::create();
    let (latest, _) = releases::check(None).await.unwrap().unwrap();
    for kind in [Kind::Setup, Kind::Portable, Kind::Mac] {
        let package = latest
            .package(kind)
            .unwrap_or_else(|| panic!("Missing {kind:?}"));
        let mut previous = 0;
        files::download(&dir.0, package, |percent| {
            assert!(percent >= previous && percent <= 100);
            previous = percent;
        })
        .await
        .unwrap();
        assert_eq!(previous, 100);
        let (path, _) = files::verify(&dir.0, package).unwrap();
        println!("Verified {} ({})", package.filename(), package.sha256);
        fs::remove_file(path).unwrap();
    }
}
