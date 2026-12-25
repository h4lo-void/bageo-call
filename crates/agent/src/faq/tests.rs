// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

use std::path::PathBuf;

use chrono::NaiveDate;
use unicode_segmentation::UnicodeSegmentation;

use super::*;

fn root(tag: &str) -> PathBuf {
    let p = std::env::temp_dir().join(format!("bageo-faq-{tag}-{}", uuid::Uuid::new_v4().simple()));
    std::fs::create_dir_all(p.join("config")).unwrap();
    p
}

fn drop_root(p: &PathBuf) {
    let _ = std::fs::remove_dir_all(p);
}

fn tea() -> Item {
    Item {
        id: "i1".into(),
        kind: Kind::Price,
        group: "drinks".into(),
        name: "black tea".into(),
        prices: vec!["large 40".into(), "medium ????".into()],
        addons: vec!["pearls add 10".into()],
        detail: String::new(),
        from: None,
        until: None,
        contacts_only: false,
        updated_at: String::new(),
    }
}

#[test]
fn a_missing_file_is_an_empty_book() {
    let dir = root("missing");
    let store = Store::new(&dir);
    let loaded = store.load();
    assert!(matches!(loaded, Loaded::Empty));
    assert!(loaded.for_call().is_empty());
    assert!(loaded.writable());
    drop_root(&dir);
}

#[test]
fn save_bumps_rev_and_a_stale_rev_does_not_write() {
    let dir = root("rev");
    let store = Store::new(&dir);
    let mut faq = Faq::empty();
    faq.items.push(tea());
    let saved = store.save(&faq, 0).unwrap();
    assert_eq!(saved.rev, 1);
    assert!(store.faq_path().is_file());
    let again = store.load().faq().unwrap().clone();
    assert_eq!(again.rev, 1);
    assert_eq!(again.items[0].name, "black tea");
    assert!(again.items[0].unsure());
    let err = store.save(&faq, 0).unwrap_err();
    assert!(err.just_changed());
    assert_eq!(err.code(), "just_changed");
    assert_eq!(store.load().faq().unwrap().rev, 1);
    drop_root(&dir);
}

#[test]
fn a_newer_file_is_view_only_and_a_call_sees_nothing() {
    let dir = root("newer");
    let store = Store::new(&dir);
    let body = br#"{"version": 9, "rev": 3, "items": [{"id": "i1", "kind": "price", "name": "secret"}]}"#;
    std::fs::write(store.faq_path(), body).unwrap();
    let loaded = store.load();
    assert!(matches!(loaded, Loaded::Newer { version: 9 }));
    assert!(loaded.for_call().is_empty());
    assert!(!loaded.writable());
    let err = store.save(&Faq::empty(), 3).unwrap_err();
    assert!(matches!(err, SaveError::Newer { version: 9 }));
    assert_eq!(std::fs::read(store.faq_path()).unwrap(), body);
    assert!(!dir.join("config").join("faq.json.unreadable").exists());
    drop_root(&dir);
}

#[test]
fn a_broken_file_is_renamed_and_a_second_one_does_not_overwrite_it() {
    let dir = root("broken");
    let store = Store::new(&dir);
    std::fs::write(store.faq_path(), b"{").unwrap();
    assert!(matches!(store.load(), Loaded::Unreadable));
    assert!(!store.faq_path().exists());
    let aside = dir.join("config").join("faq.json.unreadable");
    assert_eq!(std::fs::read(&aside).unwrap(), b"{");
    std::fs::write(store.faq_path(), b"[").unwrap();
    assert!(matches!(store.load(), Loaded::Unreadable));
    assert_eq!(std::fs::read(&aside).unwrap(), b"{");
    let extra = std::fs::read_dir(dir.join("config"))
        .unwrap()
        .filter_map(|e| e.ok())
        .filter(|e| e.file_name().to_string_lossy().starts_with("faq.json.unreadable."))
        .count();
    assert_eq!(extra, 1);
    drop_root(&dir);
}

#[test]
fn a_failed_write_leaves_the_previous_file() {
    let dir = root("half");
    let store = Store::new(&dir);
    let saved = store.save(&Faq::empty(), 0).unwrap();
    let before = std::fs::read(store.faq_path()).unwrap();
    let tmp = dir.join("config").join(".faq.json.tmp");
    std::fs::create_dir(&tmp).unwrap();
    let mut next = saved.clone();
    next.refuse.push("cost".into());
    assert!(store.save(&next, saved.rev).is_err());
    assert_eq!(std::fs::read(store.faq_path()).unwrap(), before);
    assert_eq!(store.load().faq().unwrap().rev, saved.rev);
    drop_root(&dir);
}

#[test]
fn old_unsure_and_cancel_fields_are_not_kept() {
    let dir = root("old");
    let store = Store::new(&dir);
    let body = r#"{
        "version": 1,
        "rev": 2,
        "rules": {"cancel_notice_minutes": 1440, "late_hold": "10 minutes"},
        "items": [{"id": "i1", "kind": "price", "name": "tea", "prices": ["large 40"], "unsure": true}]
    }"#;
    std::fs::write(store.faq_path(), body).unwrap();
    let faq = store.load().faq().unwrap().clone();
    assert_eq!(faq.rules.late_hold, "10 minutes");
    assert!(!faq.items[0].unsure());
    let saved = store.save(&faq, 2).unwrap();
    let text = std::fs::read_to_string(store.faq_path()).unwrap();
    assert!(!text.contains("unsure"));
    assert!(!text.contains("cancel_notice"));
    assert_eq!(saved.rev, 3);
    drop_root(&dir);
}

#[test]
fn visible_length_does_not_cut_a_cluster() {
    let samples = [
        "ก้",
        "é",
        "e\u{0301}",
        "ש",
        "ا\u{064E}",
        "می\u{200C}روم",
        "क",
        "कि",
        "ă",
        "a\u{0306}",
        "й",
        "👨‍👩‍👧",
        "👨\u{200D}👩\u{200D}👧",
        "🇹🇭",
        "\u{200F}عربي",
    ];
    for s in samples {
        assert_eq!(s.graphemes(true).count(), grapheme_len(s), "{s:?}");
        for n in 0..=grapheme_len(s) + 1 {
            let cut = take_visible(s, n);
            let clusters: Vec<&str> = s.graphemes(true).collect();
            let expect: String = clusters.iter().take(n).copied().collect();
            assert_eq!(cut, expect, "{s:?} at {n}");
            assert!(s.starts_with(&cut), "{s:?}");
        }
    }
    let mixed = "泰ก้ع\u{200F}רمی\u{200C}हिếй👨‍👩‍👧";
    for n in [0, 1, 2, 3, 5, 8, 20, 100] {
        let cut = take_visible(&mixed, n);
        assert_eq!(cut, mixed.graphemes(true).take(n).collect::<String>());
    }
}

#[test]
fn direction_marks_stay_in_the_text() {
    let raw = "large\u{200F} 40";
    assert!(clean_text(raw).contains('\u{200F}'));
    assert!(!clean_text("a\u{0007}b").contains('\u{0007}'));
}

#[test]
fn an_empty_book_speaks_nothing() {
    let today = NaiveDate::from_ymd_opt(2027, 2, 5).unwrap();
    let block = prompt_block(&Faq::empty(), &[], &SpokenSettings::empty(), today, Lang::En, false);
    assert_eq!(block.text, "");
    assert!(block.omitted.is_empty());
}

#[test]
fn a_price_with_question_marks_is_not_spoken_and_the_other_line_is() {
    let today = NaiveDate::from_ymd_opt(2027, 2, 5).unwrap();
    let mut faq = Faq::empty();
    let mut item = tea();
    item.prices = vec!["large 40".into(), "medium ??".into()];
    faq.items.push(item);
    let block = prompt_block(&faq, &[], &SpokenSettings::empty(), today, Lang::ZhTw, false);
    assert!(block.text.contains("black tea large 40"));
    assert!(!block.text.contains("??"));
    assert!(!block.text.contains("medium"));
}

#[test]
fn contacts_only_and_public_share_one_limit() {
    let today = NaiveDate::from_ymd_opt(2027, 2, 5).unwrap();
    let mut faq = Faq::empty();
    let big = "字".repeat(3000);
    faq.items.push(Item {
        id: "pub".into(),
        kind: Kind::Qa,
        group: String::new(),
        name: "q".into(),
        prices: vec![],
        addons: vec![],
        detail: big.clone(),
        from: None,
        until: None,
        contacts_only: false,
        updated_at: String::new(),
    });
    faq.items.push(Item {
        id: "priv".into(),
        kind: Kind::Qa,
        group: String::new(),
        name: "secret".into(),
        prices: vec![],
        addons: vec![],
        detail: big,
        from: None,
        until: None,
        contacts_only: true,
        updated_at: String::new(),
    });
    let stranger = prompt_block(&faq, &[], &SpokenSettings::empty(), today, Lang::En, false);
    assert!(stranger.text.contains('q'));
    assert!(!stranger.text.contains("secret"));
    assert!(!stranger.omitted.iter().any(|id| id == "priv"));
    let friend = prompt_block(&faq, &[], &SpokenSettings::empty(), today, Lang::En, true);
    assert!(friend.omitted.iter().any(|id| id == "priv"), "{:?}", friend.omitted);
    assert!(!friend.text.contains("secret"));
    assert!(grapheme_len(&friend.text) <= PROMPT_MAX);
}

#[test]
fn an_item_that_does_not_fit_is_left_out_whole() {
    let today = NaiveDate::from_ymd_opt(2027, 2, 5).unwrap();
    let mut faq = Faq::empty();
    for (id, n) in [("a", 2000), ("b", 2000), ("c", 2500)] {
        faq.items.push(Item {
            id: id.into(),
            kind: Kind::Qa,
            group: String::new(),
            name: id.into(),
            prices: vec![],
            addons: vec![],
            detail: "字".repeat(n),
            from: None,
            until: None,
            contacts_only: false,
            updated_at: String::new(),
        });
    }
    let block = prompt_block(&faq, &[], &SpokenSettings::empty(), today, Lang::En, true);
    assert!(block.omitted.iter().any(|id| id == "c"));
    assert!(!block.text.contains(&"字".repeat(2500)));
    assert!(grapheme_len(&block.text) <= PROMPT_MAX);
}

#[test]
fn expired_and_name_only_items_are_not_spoken() {
    let today = NaiveDate::from_ymd_opt(2027, 6, 1).unwrap();
    let mut faq = Faq::empty();
    faq.items.push(Item {
        id: "old".into(),
        kind: Kind::Price,
        group: String::new(),
        name: "mango".into(),
        prices: vec!["120".into()],
        addons: vec![],
        detail: String::new(),
        from: Some("2027-05-01".into()),
        until: Some("2027-05-31".into()),
        contacts_only: false,
        updated_at: String::new(),
    });
    faq.items.push(Item {
        id: "bare".into(),
        kind: Kind::Price,
        group: String::new(),
        name: "unnamed".into(),
        prices: vec!["??".into()],
        addons: vec![],
        detail: String::new(),
        from: None,
        until: None,
        contacts_only: false,
        updated_at: String::new(),
    });
    let block = prompt_block(&faq, &[], &SpokenSettings::empty(), today, Lang::En, false);
    assert_eq!(block.text, "");
    assert!(block.omitted.is_empty());
}

#[test]
fn a_closure_reason_is_optional() {
    let today = NaiveDate::from_ymd_opt(2027, 2, 1).unwrap();
    let notes = [
        ClosureNote { from: today, to: today, reason: None },
        ClosureNote {
            from: NaiveDate::from_ymd_opt(2027, 2, 5).unwrap(),
            to: NaiveDate::from_ymd_opt(2027, 2, 10).unwrap(),
            reason: Some("holiday".into()),
        },
    ];
    let block = prompt_block(&Faq::empty(), &notes, &SpokenSettings::empty(), today, Lang::ZhTw, false);
    assert!(block.text.contains("2027-02-01"));
    assert!(block.text.contains("2027-02-05 到 2027-02-10: holiday"));
    assert!(block.text.contains(&label(Lang::ZhTw, "section.closures")));
}

#[test]
fn field_names_come_from_the_pack_and_other_languages_use_english() {
    assert_eq!(label(Lang::ZhTw, "section.hours"), "營業時間");
    assert_eq!(label(Lang::En, "header"), "# Bageo FAQ v1");
    assert_eq!(label(Lang::Ja, "rules.cancel"), "キャンセルは何日前");
    let ext = Lang::parse_any("ar-EG").unwrap();
    assert!(matches!(ext, Lang::Ext(_)));
    assert_eq!(label(ext, "section.prices"), label(Lang::En, "section.prices"));
    let keys = [
        "header", "end", "section.hours", "section.closures", "section.rules", "section.info", "section.prices", "section.qa",
        "section.refuse", "day.1", "day.7", "closed", "hours.last_order", "rules.cancel", "info.parcel", "item.name", "item.price",
        "yes", "no", "qa.q", "qa.a", "to", "unit.minute", "unit.day", "addon_add", "unlimited",
    ];
    for lang in label_langs() {
        for key in keys {
            let hit = rows().iter().any(|(l, k, v)| *l == lang && *k == key && !v.is_empty());
            assert!(hit, "{lang} missing {key}");
        }
    }
}
