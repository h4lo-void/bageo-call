// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

//! A start after the program stopped in the middle of calls.

use super::*;

fn temp_root(tag: &str) -> PathBuf {
    std::env::temp_dir().join(format!("bageo-interrupted-{tag}-{}", Uuid::new_v4().simple()))
}

/// Calls left as the program left them when it was killed: nothing finalized.
async fn killed_in_the_middle(root: &Path) -> (String, String) {
    let store = CallStore::new(root.to_path_buf(), true, false);
    let a = store.start("pixel-1", "+15555550100", 16_000, "active").await.unwrap();
    let b = store.start("pixel-2", "", 16_000, "ringing").await.unwrap();
    let ids = (a.id.clone(), b.id.clone());
    std::mem::forget((a, b));
    // The second row is written in the background.
    for _ in 0..200 {
        let text = fs::read_to_string(index_path(root)).unwrap_or_default();
        if text.contains(&ids.0) && text.contains(&ids.1) {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
    ids
}

#[tokio::test]
async fn calls_left_live_are_over_after_the_restart_and_can_be_deleted() {
    let root = temp_root("delete");
    let (a, b) = killed_in_the_middle(&root).await;
    let store = CallStore::new(root.clone(), true, false);
    assert!(store.live_calls().await.is_empty(), "updates and the phone switch wait for no call");
    for id in [&a, &b] {
        let rec = store.get(id).await.unwrap();
        assert_eq!(rec.status, "ended");
        assert!(rec.ended_at.is_some());
        assert!(rec.events.iter().any(|e| e == "interrupted"), "{:?}", rec.events);
    }
    assert_eq!(store.delete_call(&a).await, Ok(true));
    assert_eq!(store.delete_all_finished().await.0, 1);
    // It stays so on disk.
    assert!(CallStore::new(root.clone(), true, false).list().await.is_empty());
    let _ = fs::remove_dir_all(&root);
}

#[tokio::test]
async fn one_bad_record_leaves_the_others() {
    let root = temp_root("bad");
    let (a, b) = killed_in_the_middle(&root).await;
    let mut index: serde_json::Value = serde_json::from_slice(&fs::read(index_path(&root)).unwrap()).unwrap();
    for c in index["calls"].as_array_mut().unwrap() {
        if c["id"] == b.as_str() {
            c["duration_ms"] = "not a number".into();
        }
    }
    fs::write(index_path(&root), serde_json::to_vec(&index).unwrap()).unwrap();
    let store = CallStore::new(root.clone(), true, false);
    let calls = store.list().await;
    assert_eq!(calls.len(), 1);
    assert_eq!((calls[0].id.as_str(), calls[0].status.as_str()), (a.as_str(), "ended"));
    let _ = fs::remove_dir_all(&root);
}

/// What waits for the end of a call to be seen to waits for each of them, and not
/// for one that is stuck.
#[test]
fn an_end_that_is_stuck_is_not_waited_for() {
    let root = temp_root("wrap-up");
    let store = CallStore::new(root.clone(), true, false);
    assert!(!store.wrapping_up());
    let (one, other) = (store.wrap_up(), store.wrap_up());
    drop(one);
    assert!(store.wrapping_up());
    let now = Instant::now();
    assert!(store.wrapping_up_at(now + WRAP_UP_MAX - std::time::Duration::from_secs(1)));
    assert!(!store.wrapping_up_at(now + WRAP_UP_MAX));
    drop(other);
    assert!(!store.wrapping_up());
    let _ = fs::remove_dir_all(&root);
}

/// The mark that a call was not defended is in the index at connect. A hard
/// stop still has it. A call that never got the mark does not grow one.
#[tokio::test]
async fn m277_defence_off_mark_survives_a_hard_stop() {
    let root = temp_root("defence");
    let store = CallStore::new(root.clone(), true, false);
    let marked = store.start("pixel-1", "+15555550100", 16_000, "active").await.unwrap();
    let plain = store.start("pixel-2", "+15555550101", 16_000, "active").await.unwrap();
    let (marked_id, plain_id) = (marked.id.clone(), plain.id.clone());
    store.note_live(&marked_id, crate::SCAM_DEFENCE_OFF).await;
    std::mem::forget((marked, plain));
    for _ in 0..200 {
        let text = fs::read_to_string(index_path(&root)).unwrap_or_default();
        if text.contains(crate::SCAM_DEFENCE_OFF) && text.contains(&plain_id) {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
    let again = CallStore::new(root.clone(), true, false);
    let kept = again.get(&marked_id).await.unwrap();
    assert!(kept.events.iter().any(|e| e == crate::SCAM_DEFENCE_OFF), "{:?}", kept.events);
    assert!(kept.events.iter().any(|e| e == "interrupted"), "{:?}", kept.events);
    let old = again.get(&plain_id).await.unwrap();
    assert!(!old.events.iter().any(|e| e == crate::SCAM_DEFENCE_OFF), "no mark stays no mark: {:?}", old.events);
    assert!(old.events.iter().any(|e| e == "interrupted"));
    let _ = fs::remove_dir_all(&root);
}

#[tokio::test]
async fn a_call_that_ended_normally_is_left_as_it_was() {
    let root = temp_root("normal");
    let store = CallStore::new(root.clone(), true, false);
    let call = store.start("pixel-1", "+15555550100", 16_000, "active").await.unwrap();
    let before = store.finalize(call, "ended").await;
    let after = CallStore::new(root.clone(), true, false).get(&before.id).await.unwrap();
    assert_eq!(serde_json::to_value(&after).unwrap(), serde_json::to_value(&before).unwrap());
    let _ = fs::remove_dir_all(&root);
}
