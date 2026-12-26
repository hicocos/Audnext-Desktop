//! Only invoked by the loopback session fixture; no secrets on disk.
use audnext_site::{LoginStore, Result, Section, Session, Site};
use std::sync::{Arc, Mutex};
use zeroize::Zeroizing;

#[derive(Clone, Default)]
struct Memory(Arc<Mutex<Option<Zeroizing<Vec<u8>>>>>);
impl LoginStore for Memory {
    fn load(&self) -> Result<Zeroizing<Vec<u8>>> {
        self.0.lock().unwrap().clone().ok_or("empty")
    }
    fn save(&self, bytes: &[u8]) -> Result<()> {
        let mut current = self.0.lock().unwrap();
        assert!(current.is_none(), "old refresh not consumed");
        *current = Some(Zeroizing::new(bytes.to_vec()));
        Ok(())
    }
    fn clear(&self) -> Result<()> {
        self.0.lock().unwrap().take();
        Ok(())
    }
}

#[tokio::test]
#[ignore = "run through python3 tests/session_smoke.py --protocol"]
async fn automatic_rotation() {
    let port = std::env::var("AUDNEXT_SMOKE_PORT")
        .unwrap()
        .parse::<u16>()
        .unwrap();
    let origin = format!("https://127.0.0.1:{port}");
    let mode = std::env::var("AUDNEXT_PROTOCOL_CASE").unwrap();
    let site = Site::connect(&origin).await.unwrap();
    let mut session = site
        .login("fixture-reader", "fixture-password", None)
        .await
        .unwrap();
    let vault = Memory::default();
    session.remember(Box::new(vault.clone())).unwrap();
    assert!(session.remembered());
    let initial = vault.load().unwrap();
    assert_eq!(
        session
            .books(Section::Shelf, "", None, 50)
            .await
            .unwrap()
            .items
            .len(),
        1
    );
    let next = vault.load().unwrap();
    assert!(*next != *initial);
    for secret in [
        "fixture-reader",
        "fixture-password",
        &"a".repeat(43),
        &"c".repeat(43),
    ] {
        assert!(!std::str::from_utf8(&next).unwrap().contains(secret));
    }
    let device = session.device_id();
    drop(session);
    if mode == "expired" || mode == "corrupt" {
        let mut saved: serde_json::Value = serde_json::from_slice(&next).unwrap();
        saved["until"] = 1.into();
        vault.clear().unwrap();
        vault
            .save(
                if mode == "expired" {
                    serde_json::to_vec(&saved).unwrap()
                } else {
                    b"invalid".to_vec()
                }
                .as_slice(),
            )
            .unwrap();
    }
    let mut attempt = Session::restore(Box::new(vault.clone())).await;
    if mode == "preflight" {
        assert!(attempt.is_err() && *vault.load().unwrap() == *next);
        attempt = Session::restore(Box::new(vault.clone())).await;
    }
    if matches!(mode.as_str(), "normal" | "preflight") {
        let mut restored = attempt.unwrap();
        assert!(restored.remembered());
        assert_eq!(restored.device_id(), device);
        assert_eq!(restored.identity().0, origin);
        assert_eq!(
            restored
                .books(Section::Shelf, "", None, 50)
                .await
                .unwrap()
                .items
                .len(),
            1
        );
        assert!(*vault.load().unwrap() != *next);
        restored.logout().await.unwrap();
    } else {
        assert!(attempt.is_err());
    }
    assert!(vault.load().is_err());
    assert!(Session::restore(Box::new(vault)).await.is_err());
}
