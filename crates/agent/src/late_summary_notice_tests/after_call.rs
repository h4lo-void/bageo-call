// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

//! A call that agreed to an appointment, and a summary that calls it a sales call
//! only later.

use super::*;
use crate::appointments::calendar_calls::{agree_with, on, settings, world, World, PHONE};
use crate::appointments::Reply;
use crate::summary_retry::Redo as _;

const CALLER: &str = "0912000001";
const SAID: &str = "接聽：喂，你好\n對方：我想約時間剪頭髮\n接聽：好，幫您記下了\n對方：謝謝，掰掰\n";
const PITCH: &str = "對方：業務\n事情：推銷電話：客戶管理軟體\nAI 回覆：約了時間\n要處理：不用";

/// (start, status) of the appointments that wait or stand.
async fn standing(w: &World) -> Vec<(String, String)> {
    let mut all: Vec<_> = w.store.list(0).await.into_iter().filter_map(|t| t.appointment).filter(|a| a.status != "declined").map(|a| (a.start, a.status)).collect();
    all.sort();
    all
}

fn events(w: &World) -> usize {
    w.cal.lock().unwrap().events.len()
}

/// `n` appointments are agreed on, two and three days from now.
async fn agreed(s: &appointments::ApptSession, n: usize) -> Vec<String> {
    let all = [(on(2, 10), "Haircut"), (on(3, 11), "Color")];
    for (start, title) in &all[..n] {
        agree_with(s, start, json!({ "title": title, "replaces_previous": false })).await;
    }
    assert_eq!(s.book.outcomes().len(), n);
    all[..n].iter().map(|(start, _)| start.clone()).collect()
}

/// The quota is out when a call that agreed to a time ends, and the summary written
/// later calls it a sales call: the booking goes as it would have at once, its
/// caller hears nothing and the owner reads why. Not one the owner has seen to,
/// one its caller was texted about, or one of a caller who is trusted or rang
/// about the owner's own matter.
#[tokio::test]
async fn a_late_sales_summary_takes_the_booking_off() {
    const OWN_MATTER: &str = "接聽：喂？\n對方：您反映的信用卡額度調整好了，分期的部分也可以跟您說明\n";
    let cases = ["plain", "accepted", "declined", "moved", "texted", "trusted", "own matter"];
    let mut wrong = Vec::new();
    for shop in [true, false] {
        for mode in ["hold", "direct"] {
            for case in cases {
                // Accepting and declining are for one that waits, moving and the text for one that is booked.
                if (matches!(case, "accepted" | "declined") && mode == "direct") || (matches!(case, "moved" | "texted") && mode == "hold") {
                    continue;
                }
                let name = format!("shop={shop} {mode} {case}");
                let w = world("rw").await;
                let (url, asked) = summary_service(vec![None, Some(PITCH.to_string())]).await;
                let (state, root) = state_with(&w, &url);
                if case == "texted" {
                    w.reg.set_supports_sms(PHONE, true).await;
                    state.settings_store.apply_patch(&json!({ "appointment_sms": true })).unwrap();
                }
                let mut rt = settings(mode);
                rt.shop_mode = shop;
                let s = w.call_with(&rt, CALLER).await;
                let start = agreed(&s, 1).await.remove(0);
                let said = if case == "own matter" { OWN_MATTER } else { SAID };
                let (call_id, notes) = summed_up(&state, &s, said, &[]).await;
                drop(s);
                assert_eq!(standing(&w).await.len(), 1, "{name}: there at first");
                let input = asked.lock().unwrap()[0]["messages"][1]["content"].as_str().unwrap().to_string();
                assert_eq!(summary::booking_check(&input).is_some(), !shop && mode == "hold", "{name}: both ways past the wish are covered");
                let rt = state.settings_store.snapshot();
                let owner = appointments::Owner { rt: &rt, console: "", store: &w.store, calls: &state.calls, control: Some(&w.reg) };
                let id = w.store.list(0).await.remove(0).id;
                match case {
                    "accepted" => drop(owner.decide(&id, true, Some(Reply::None), None).await.unwrap()),
                    "declined" => drop(owner.decide(&id, false, Some(Reply::None), None).await.unwrap()),
                    "moved" => assert!(owner.move_to(&id, &on(2, 13), Some(Reply::None), false).await.unwrap().is_ok(), "{name}"),
                    "texted" => assert_eq!(w.cal.lock().unwrap().texts.len(), 1, "{name}"),
                    _ => {}
                }
                let before = (standing(&w).await, events(&w), w.cal.lock().unwrap().texts.len());
                let p = summary_retry::Pending {
                    call_id: call_id.clone(), caller: CALLER.into(), serial: PHONE.into(), input, trusted: case == "trusted",
                    stand_in: notes.summary.clone(), notify: true, callback: false, scam: false, sim_country: Some("tw".into()),
                    call_at: chrono::Utc::now(), due: chrono::Utc::now(), tries: 0,
                };
                let redo = SummaryRedo { state: state.clone() };
                let summary_retry::Attempt::Done(text) = redo.summarize(&p).await else { panic!("no summary") };
                for _ in 0..2 {
                    redo.finish(&p, &text).await;
                    let now = (standing(&w).await, events(&w), w.cal.lock().unwrap().texts.len());
                    let summary = state.calls.load_notes(&call_id).await.unwrap().summary;
                    let why = summary.contains("推銷來電，已自動取消預約：");
                    if case == "plain" {
                        if now != (vec![], 0, before.2) || !w.kept().is_empty() || !why || summary.contains("已排入預約") || summary.contains("預約待你確認") {
                            wrong.push(format!("{name}: {start} still there: {now:?} {summary}"));
                        }
                    } else if now != before || why {
                        wrong.push(format!("{name}: touched: {before:?} -> {now:?} {summary}"));
                    }
                }
                let _ = std::fs::remove_dir_all(root);
            }
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}
