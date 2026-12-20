// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

//! What the chat replies say, in the owner's notification language (all nine).
//!
//! [render] turns an action's structured result ([super::Outcome]) into the
//! text an adapter shows; the menu doubles as the platform's command list.

use crate::locale::Lang;

use super::command::COMMANDS;
use super::Outcome;

/// The phrases of one language. Templates fill {1}, {2}, {3} in order ([fmt]).
pub struct Words {
    /// One entry per [COMMANDS] entry, in that order: (arguments, what it does).
    pub menu: [(&'static str, &'static str); 18],
    pub help_head: &'static str,
    pub help_more: &'static str,
    pub help_free: &'static str,
    pub hint: &'static str,
    pub usage: &'static str,
    pub phones: &'static str,
    pub no_phones: &'static str,
    pub mode_ai: &'static str,
    pub mode_normal: &'static str,
    pub offline: &'static str,
    pub busy_line: &'static str,
    pub live: &'static str,
    pub calls_head: &'static str,
    pub no_calls: &'static str,
    pub hidden: &'static str,
    pub no_summary: &'static str,
    pub summary: &'static str,
    pub transcript: &'static str,
    pub open: &'static str,
    pub tasks_head: &'static str,
    pub no_tasks: &'static str,
    pub tasks_how: &'static str,
    pub errands_head: &'static str,
    pub no_errands: &'static str,
    pub contacts_head: &'static str,
    pub no_contacts: &'static str,
    pub started: &'static str,
    pub cancelled: &'static str,
    pub said: &'static str,
    pub answered: &'static str,
    pub mode_done: &'static str,
    pub mode_failed: &'static str,
    /// offline, unsupported, in_call, timeout.
    pub mode_why: [&'static str; 4],
    pub ask_errand: &'static str,
    pub ask_mode: &'static str,
    pub ask_confirm: &'static str,
    pub ask_ignore: &'static str,
    pub ask_say: &'static str,
    pub ask_answer: &'static str,
    pub confirm_how: &'static str,
    pub yes: &'static str,
    pub no: &'static str,
    /// Typed 1 / 2 cannot pick a card (several are waiting, or the one waiting
    /// came from an MCP client): say this.
    pub use_button: &'static str,
    /// A chat with no buttons already has a card: say this instead, so a
    /// typed 1 or 2 can finish that one.
    pub finish_first: &'static str,
    pub expired: &'static str,
    pub e_decided: &'static str,
    pub dropped: &'static str,
    pub too_many: &'static str,
    pub question: &'static str,
    pub question_how: &'static str,
    /// The question was not translated: the owner is reading what was said on the call.
    pub untranslated: &'static str,
    pub closed: &'static str,
    pub not_found: &'static str,
    pub no_contact: &'static str,
    pub many_contacts: &'static str,
    pub failed: &'static str,
    pub e_bad_number: &'static str,
    pub e_not_allowed: &'static str,
    pub e_no_phone: &'static str,
    pub e_no_sim: &'static str,
    pub e_no_task: &'static str,
    pub e_too_long: &'static str,
    pub e_not_on_call: &'static str,
    /// A plain reply with no AI call on the line and no question open.
    pub e_nothing_to_answer: &'static str,
    pub e_busy: &'static str,
    pub list_blocked: &'static str,
    pub list_stall: &'static str,
    pub list_white: &'static str,
    pub list_unblocked: &'static str,
}

/// {1}, {2}, {3} of a template, in order.
pub fn fmt(template: &str, args: &[&str]) -> String {
    let mut out = String::with_capacity(template.len());
    let bytes = template.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'{' {
            if let Some(rel_end) = bytes[i + 1..].iter().position(|&b| b == b'}') {
                let inner = &template[i + 1..i + 1 + rel_end];
                if !inner.is_empty() && inner.bytes().all(|b| b.is_ascii_digit()) {
                    if let Ok(idx) = inner.parse::<usize>() {
                        if let Some(arg) = idx.checked_sub(1).and_then(|k| args.get(k)) {
                            out.push_str(arg);
                            i += rel_end + 2;
                            continue;
                        }
                    }
                }
            }
        }
        let ch = template[i..].chars().next().unwrap();
        out.push(ch);
        i += ch.len_utf8();
    }
    out
}

pub fn words(lang: Lang) -> &'static Words {
    match lang {
        Lang::ZhTw => &ZH_TW,
        Lang::ZhCn => &ZH_CN,
        Lang::En | Lang::Ext(_) => &EN,
        Lang::Ja => &JA,
        Lang::Ko => &KO,
        Lang::Es => &ES,
        Lang::Fr => &FR,
        Lang::De => &DE,
        Lang::Pt => &PT,
    }
}

/// A typed yes, besides 1: the button's word and the short yes, in each language.
const YES_WORDS: &[&str] = &[
    "go ahead",
    "執行",
    "执行",
    "実行",
    "실행",
    "adelante",
    "lancer",
    "ausführen",
    "seguir",
    "是",
    "對",
    "对",
    "同意",
    "yes",
    "はい",
    "네",
    "예",
    "sí",
    "si",
    "oui",
    "ja",
    "sim",
];

/// A typed no, besides 2.
const NO_WORDS: &[&str] = &[
    "drop",
    "取消",
    "取り消し",
    "취소",
    "descartar",
    "abandonner",
    "verwerfen",
    "否",
    "不要",
    "no",
    "いいえ",
    "아니요",
    "non",
    "nein",
    "não",
    "nao",
];

fn fold_word(s: &str) -> String {
    s.trim().chars().flat_map(char::to_lowercase).collect()
}

/// 1 or 2, or a whole-message yes / no in one of the nine languages.
/// A longer sentence is not one ("是的，兩位" is an answer, not a yes).
pub fn typed_yes_no(text: &str) -> Option<bool> {
    let raw = text.trim();
    if raw == "1" || raw == "１" {
        return Some(true);
    }
    if raw == "2" || raw == "２" {
        return Some(false);
    }
    let folded = fold_word(raw);
    if folded.is_empty() {
        return None;
    }
    if YES_WORDS.iter().any(|w| fold_word(w) == folded) {
        return Some(true);
    }
    if NO_WORDS.iter().any(|w| fold_word(w) == folded) {
        return Some(false);
    }
    None
}

/// The command list for a platform's menu: (command, what it does).
pub fn menu(w: &Words) -> Vec<(&'static str, &'static str)> {
    COMMANDS.iter().zip(w.menu.iter()).map(|(c, (_, what))| (*c, *what)).collect()
}

/// "/errand <number or contact> <what to get done>".
pub fn usage_line(w: &Words, command: &str) -> String {
    match COMMANDS.iter().position(|c| *c == command) {
        Some(i) => format!("/{command} {}", w.menu[i].0).trim_end().to_string(),
        None => format!("/{command}"),
    }
}

const HELP_COMMANDS: [usize; 6] = [1, 2, 3, 4, 7, 12];

fn help(w: &Words) -> String {
    let mut s = String::from(w.help_head);
    for i in HELP_COMMANDS {
        let c = COMMANDS[i];
        let (args, what) = w.menu[i];
        let head = format!("/{c} {args}");
        s.push_str(&format!("\n{} — {what}", head.trim_end()));
    }
    s.push_str("\n\n");
    s.push_str(w.help_more);
    s.push('\n');
    s.push_str(w.help_free);
    s
}

fn mode_label(w: &Words, mode: &str) -> &'static str {
    if mode == "normal" {
        w.mode_normal
    } else {
        w.mode_ai
    }
}

/// "王小明 (0912345678)", the number alone, or "hidden number".
pub fn person(w: &Words, who: &str, number: &str) -> String {
    let who = who.trim();
    let number = number.trim();
    match (who.is_empty(), number.is_empty()) {
        (true, true) => w.hidden.to_string(),
        (true, false) => number.to_string(),
        (false, true) => who.to_string(),
        (false, false) if who == number => who.to_string(),
        (false, false) => format!("{who} ({number})"),
    }
}

/// `{who}` and `{when}` in one pass ([crate::prompt_book::fill_in]): a store
/// name that itself says `{when}` is written as it is, not turned into the time.
fn fill_held(text: &str, who: &str, when: &str) -> String {
    crate::prompt_book::fill_in(text, &[("who", &who), ("when", &when)])
}

/// The text for an error code of an action (the codes of the web API).
pub fn error_text(w: &Words, code: &str) -> String {
    match code {
        "bad_number" | "no_number" => w.e_bad_number.to_string(),
        "not_allowed" => w.e_not_allowed.to_string(),
        "no_phone" => w.e_no_phone.to_string(),
        "no_sim_for_country" | "sim_unknown" => w.e_no_sim.to_string(),
        "no_task" | "empty_text" => w.e_no_task.to_string(),
        "task_too_long" | "text_too_long" => w.e_too_long.to_string(),
        "not_on_call" => w.e_not_on_call.to_string(),
        "nothing_to_answer" => w.e_nothing_to_answer.to_string(),
        "busy" => w.e_busy.to_string(),
        "question_closed" => w.closed.to_string(),
        "already_decided" => w.e_decided.to_string(),
        other => match crate::errand_plan::error_text(crate::locale::notify_lang(), other) {
            // The errand holding the line comes with LineHeld; without it, a dash.
            Some(text) => fill_held(&text, "—", "—"),
            None => fmt(w.failed, &[other]),
        },
    }
}

/// The reply text of an action's result.
pub fn render(o: &Outcome, w: &Words) -> String {
    match o {
        Outcome::Help => help(w),
        Outcome::Hint => w.hint.to_string(),
        Outcome::Usage { command } => fmt(w.usage, &[&usage_line(w, command)]),
        Outcome::Status { version, phones, live_calls } => {
            let mut s = format!("Bageo {version}\n{}\n\n{}", fmt(w.live, &[&live_calls.to_string()]), w.phones);
            if phones.is_empty() {
                s.push('\n');
                s.push_str(w.no_phones);
            }
            for (i, p) in phones.iter().enumerate() {
                let state = if !p.connected {
                    w.offline.to_string()
                } else if p.in_call {
                    format!("{} · {}", mode_label(w, &p.mode), w.busy_line)
                } else {
                    mode_label(w, &p.mode).to_string()
                };
                s.push_str(&format!("\n{}. {} — {state}", i + 1, p.label));
            }
            s
        }
        Outcome::Calls { calls } => {
            if calls.is_empty() {
                return w.no_calls.to_string();
            }
            let mut s = String::from(w.calls_head);
            for (i, c) in calls.iter().enumerate() {
                let summary = if c.summary.is_empty() { w.no_summary } else { c.summary.as_str() };
                s.push_str(&format!("\n{}. {} · {} · {summary}", i + 1, c.when, person(w, &c.who, &c.number)));
            }
            s
        }
        Outcome::Call { call } => {
            let mut s = format!("{} · {}\n\n{}\n", call.when, person(w, &call.who, &call.number), w.summary);
            s.push_str(if call.summary.is_empty() { w.no_summary } else { call.summary.as_str() });
            if !call.transcript.is_empty() {
                s.push_str(&format!("\n\n{}\n{}", w.transcript, call.transcript));
            }
            if !call.link.is_empty() {
                s.push_str(&format!("\n\n{}: {}", w.open, call.link));
            }
            s
        }
        Outcome::Tasks { tasks } => {
            if tasks.is_empty() {
                return w.no_tasks.to_string();
            }
            let mut s = String::from(w.tasks_head);
            for (i, t) in tasks.iter().enumerate() {
                s.push_str(&format!("\n{}. {} · {}", i + 1, person(w, &t.who, &t.number), t.summary));
            }
            s.push_str("\n\n");
            s.push_str(w.tasks_how);
            s
        }
        Outcome::Decided { text, .. } => text.clone(),
        Outcome::ErrandStarted { errand } => fmt(w.started, &[&person(w, &errand.who, &errand.number), &errand.state]),
        Outcome::Errands { errands } => {
            if errands.is_empty() {
                return w.no_errands.to_string();
            }
            let mut s = String::from(w.errands_head);
            for (i, e) in errands.iter().enumerate() {
                s.push_str(&format!("\n{}. {} — {}", i + 1, person(w, &e.who, &e.number), e.state));
            }
            s
        }
        Outcome::ErrandStopped { errand } => fmt(w.cancelled, &[&person(w, &errand.who, &errand.number)]),
        Outcome::Said => w.said.to_string(),
        Outcome::Answered => w.answered.to_string(),
        Outcome::ModeSet { phone, mode } => fmt(w.mode_done, &[phone, mode_label(w, mode)]),
        Outcome::ModeFailed { phone, reason } => {
            let why = match reason.as_str() {
                "offline" => w.mode_why[0].to_string(),
                "unsupported" => w.mode_why[1].to_string(),
                "in_call" => w.mode_why[2].to_string(),
                "timeout" => w.mode_why[3].to_string(),
                other => other.to_string(),
            };
            fmt(w.mode_failed, &[phone, &why])
        }
        Outcome::Contacts { contacts } => {
            if contacts.is_empty() {
                return w.no_contacts.to_string();
            }
            let mut s = String::from(w.contacts_head);
            for (i, c) in contacts.iter().enumerate() {
                s.push_str(&format!("\n{}. {} — {}", i + 1, c.name, c.phones.join(", ")));
            }
            s
        }
        Outcome::Confirm { code, summary } => {
            let shown: String = code.chars().take(super::confirm::CODE_SHOWN).collect();
            format!("{summary}\n\n{}", fmt(w.confirm_how, &[&shown]))
        }
        Outcome::Dropped => w.dropped.to_string(),
        Outcome::Expired => w.expired.to_string(),
        Outcome::TooMany { limit } => fmt(w.too_many, &[&limit.to_string()]),
        Outcome::Closed => w.closed.to_string(),
        Outcome::NotFound { what } => fmt(w.not_found, &[what]),
        Outcome::NoContact { what } => fmt(w.no_contact, &[what]),
        Outcome::ManyContacts { names } => fmt(w.many_contacts, &[&names.join(", ")]),
        Outcome::ContactKindSet { list, number, name } => {
            let who = person(w, name, number);
            match list.as_str() {
                "blacklist" => fmt(w.list_blocked, &[&who]),
                "stall" => fmt(w.list_stall, &[&who]),
                "whitelist" => fmt(w.list_white, &[&who]),
                _ => fmt(w.list_unblocked, &[&who]),
            }
        }
        Outcome::LineHeld { code, who, when } => match crate::errand_plan::error_text(crate::locale::notify_lang(), code) {
            Some(text) => fill_held(&text, who, when),
            None => error_text(w, code),
        },
        Outcome::Failed { code } => error_text(w, code),
    }
}

/// The confirmation question for an errand: who (name and number, or the
/// number alone) and the task.
pub fn ask_errand(w: &Words, who: &str, number: &str, task: &str) -> String {
    fmt(w.ask_errand, &[&person(w, who, number), task])
}

pub fn ask_mode(w: &Words, phone: &str, mode: &str) -> String {
    fmt(w.ask_mode, &[phone, mode_label(w, mode)])
}

const EN: Words = Words {
    menu: [
        ("", "List the commands"),
        ("", "Bageo and phone status"),
        ("[count] [date] [filter] [keyword]", "Recent calls"),
        ("<#>", "View one call"),
        ("", "Pending to-dos"),
        ("<#>", "Accept a to-do"),
        ("<#>", "Ignore a to-do"),
        ("<number or contact> <what to get done>", "Have the AI make a call for you"),
        ("", "AI calls and their results"),
        ("[#]", "Stop an AI call"),
        ("[#] <text>", "Tell the AI something during its call"),
        ("<text>", "Answer the question the AI asked you"),
        ("<phone> ai|normal", "Switch answering mode"),
        ("<name>", "Find a contact"),
        ("<number> [name/reason]", "Add to blacklist"),
        ("<number> [name/note]", "Add to stall list"),
        ("<number> [name/note]", "Add to whitelist"),
        ("<number>", "Remove from blacklist / stall list"),
    ],
    help_head: "Commands:",
    help_more: "All commands: https://github.com/h4lo-void/bageo-call/blob/main/docs/en/CHAT_COMMANDS.md",
    help_free: "Or just type what you need (e.g. “who called yesterday?”). Key actions ask first.",
    hint: "I didn't get that. Send /help for the commands.",
    usage: "Use: {1}",
    phones: "Phones",
    no_phones: "No phone connected to Bageo.",
    mode_ai: "AI answers",
    mode_normal: "normal phone",
    offline: "offline",
    busy_line: "in a call",
    live: "Calls in progress: {1}",
    calls_head: "Calls",
    no_calls: "No calls match.",
    hidden: "Hidden number",
    no_summary: "(no summary yet)",
    summary: "Summary",
    transcript: "Transcript (excerpt)",
    open: "Open in the console",
    tasks_head: "Pending to-dos",
    no_tasks: "No pending to-dos.",
    tasks_how: "/confirm # to accept, /ignore # to ignore",
    errands_head: "AI calls",
    no_errands: "No AI calls yet.",
    contacts_head: "Contacts",
    no_contacts: "No contact matches.",
    started: "AI call to {1}: {2}",
    cancelled: "Stopped: {1}",
    said: "Sent to the AI.",
    answered: "Your answer went to the AI.",
    mode_done: "{1}: {2}",
    mode_failed: "{1} was not switched: {2}",
    mode_why: ["the phone is offline", "app doesn't support switching", "it is in a call", "phone didn't respond"],
    ask_errand: "Have the AI call {1} to:\n{2}",
    ask_mode: "Switch {1} to “{2}”?",
    ask_confirm: "Accept this to-do?\n{1}",
    ask_ignore: "Ignore this to-do?\n{1}",
    ask_say: "Tell the AI on the call:\n“{1}”?",
    ask_answer: "Answer the AI's question:\n“{1}”?",
    confirm_how: "Reply 1 to go ahead, 2 to drop ({1}, 2 min).",
    yes: "Go ahead",
    no: "Drop",
    use_button: "Press the button on the card to answer.",
    finish_first: "Finish the card already waiting (reply 1 or 2).",
    expired: "Confirmation expired. Send the command again.",
    e_decided: "That to-do was already decided.",
    dropped: "Dropped.",
    too_many: "Hourly limit ({1} calls) reached. Try later or use the console.",
    question: "The AI on the call to {1} asks you:\n{2}",
    question_how: "Tap an answer or reply to this message within {1} seconds.",
    untranslated: "Original",
    closed: "Timed out; the AI went on.",
    not_found: "“{1}” not found. Check the number in /calls, /tasks or /errands.",
    no_contact: "“{1}” not found.",
    many_contacts: "Multiple matches: {1}. Enter the number or full name.",
    failed: "That didn't work ({1}).",
    e_bad_number: "Invalid number.",
    e_not_allowed: "Emergency, short and premium-rate numbers are never dialed.",
    e_no_phone: "No AI-mode phone connected.",
    e_no_sim: "No connected phone has a SIM for this country.",
    e_no_task: "Tell the AI what to do on the call.",
    e_too_long: "That text is too long.",
    e_not_on_call: "That call is no longer active.",
    e_nothing_to_answer: "No AI call is waiting for your answer right now. Send /help for the commands.",
    e_busy: "That AI call is still under way.",
    list_blocked: "Added to blacklist: {1}",
    list_stall: "Added to the stall list: {1}",
    list_white: "Added to whitelist: {1}",
    list_unblocked: "Removed from list: {1}",
};

const ZH_TW: Words = Words {
    menu: [
        ("", "列出指令"),
        ("", "Bageo 與手機狀態"),
        ("[筆數] [日期] [篩選] [關鍵字]", "最近的通話"),
        ("<#>", "查看單通詳情"),
        ("", "待處理事項"),
        ("<#>", "同意待處理事項"),
        ("<#>", "忽略待處理事項"),
        ("<號碼或聯絡人> <要辦的事>", "叫 AI 幫你打電話"),
        ("", "AI 代打的電話與結果"),
        ("[#]", "停止 AI 代打"),
        ("[#] <內容>", "通話中交代 AI 一句話"),
        ("<內容>", "回答 AI 問你的問題"),
        ("<手機> ai|normal", "切換接聽模式"),
        ("<名字>", "找聯絡人"),
        ("<號碼> [名稱/原因]", "加入黑名單"),
        ("<號碼> [名稱/備註]", "加入拖延名單"),
        ("<號碼> [名稱/備註]", "加入白名單"),
        ("<號碼>", "解除黑名單／拖延名單"),
    ],
    help_head: "可用指令：",
    help_more: "全部指令：https://github.com/h4lo-void/bageo-call/blob/main/docs/zh-TW/CHAT_COMMANDS.md",
    help_free: "也可直接輸入需求（如「昨天有誰打來」），重要操作會先請你確認。",
    hint: "看不懂這句。傳 /help 看指令。",
    usage: "用法：{1}",
    phones: "手機",
    no_phones: "尚未有手機連上 Bageo。",
    mode_ai: "AI 接聽",
    mode_normal: "一般手機",
    offline: "離線",
    busy_line: "通話中",
    live: "進行中的通話：{1}",
    calls_head: "通話紀錄",
    no_calls: "沒有符合的通話。",
    hidden: "未顯示號碼",
    no_summary: "（還沒有摘要）",
    summary: "摘要",
    transcript: "逐字稿節錄",
    open: "在控制台打開",
    tasks_head: "待處理事項",
    no_tasks: "目前沒有待處理事項。",
    tasks_how: "/confirm # 同意，/ignore # 忽略",
    errands_head: "AI 代打",
    no_errands: "還沒有 AI 代打的電話。",
    contacts_head: "聯絡人",
    no_contacts: "沒有符合的聯絡人。",
    started: "AI 代打 {1}：{2}",
    cancelled: "已停止：{1}",
    said: "已轉告 AI。",
    answered: "你的回答已交給 AI。",
    mode_done: "{1}：{2}",
    mode_failed: "{1} 沒有切換：{2}",
    mode_why: ["手機離線", "App 不支援切換", "手機通話中", "手機未回應"],
    ask_errand: "讓 AI 打給 {1}：\n{2}",
    ask_mode: "把 {1} 切到「{2}」？",
    ask_confirm: "同意這件待處理事項？\n{1}",
    ask_ignore: "忽略這件待處理事項？\n{1}",
    ask_say: "要 AI 在通話中說：\n「{1}」？",
    ask_answer: "這樣回答 AI 的問題：\n「{1}」？",
    confirm_how: "2 分鐘內回 1 執行、2 取消（{1}）。",
    yes: "執行",
    no: "取消",
    use_button: "請按卡上的按鈕回覆。",
    finish_first: "請先處理前一張（回覆 1 或 2）。",
    expired: "確認已失效，請重新操作。",
    e_decided: "這件待處理事項已處理過。",
    dropped: "已取消。",
    too_many: "每小時上限 {1} 通，請稍後再試或改用控制台。",
    question: "正在打給 {1} 的 AI 問你：\n{2}",
    question_how: "{1} 秒內點選答案，或回覆這則訊息。",
    untranslated: "原文",
    closed: "已逾時，AI 已繼續通話。",
    not_found: "找不到「{1}」，請用 /calls、/tasks 或 /errands 查編號。",
    no_contact: "找不到「{1}」。",
    many_contacts: "找到多位聯絡人：{1}，請提供號碼或全名。",
    failed: "沒有成功（{1}）。",
    e_bad_number: "號碼格式無法撥打。",
    e_not_allowed: "緊急、短碼和加值付費號碼一律不撥。",
    e_no_phone: "目前沒有可撥打的 AI 模式手機。",
    e_no_sim: "找不到符合此號碼國家的 SIM 卡。",
    e_no_task: "請說明要代打的事項。",
    e_too_long: "內容太長了。",
    e_not_on_call: "這通電話已不在線上。",
    e_nothing_to_answer: "現在沒有 AI 代打在等你回覆。傳 /help 看指令。",
    e_busy: "這通 AI 代打還在進行中。",
    list_blocked: "已加入黑名單：{1}",
    list_stall: "已加入拖延名單：{1}",
    list_white: "已加入白名單：{1}",
    list_unblocked: "已移出名單：{1}",
};

const ZH_CN: Words = Words {
    menu: [
        ("", "列出指令"),
        ("", "Bageo 和手机状态"),
        ("[条数] [日期] [筛选] [关键字]", "最近的通话"),
        ("<#>", "查看单通详情"),
        ("", "待处理事项"),
        ("<#>", "同意待处理事项"),
        ("<#>", "忽略待处理事项"),
        ("<号码或联系人> <要办的事>", "让 AI 帮你打电话"),
        ("", "AI 代打的电话和结果"),
        ("[#]", "停止 AI 代打"),
        ("[#] <内容>", "通话中交代 AI 一句话"),
        ("<内容>", "回答 AI 问你的问题"),
        ("<手机> ai|normal", "切换接听模式"),
        ("<名字>", "找联系人"),
        ("<号码> [名称/原因]", "加入黑名单"),
        ("<号码> [名称/备注]", "加入拖延名单"),
        ("<号码> [名称/备注]", "加入白名单"),
        ("<号码>", "解除黑名单／拖延名单"),
    ],
    help_head: "可用指令：",
    help_more: "全部指令：https://github.com/h4lo-void/bageo-call/blob/main/docs/zh-CN/CHAT_COMMANDS.md",
    help_free: "也可直接输入需求（如“昨天有谁打来”），重要操作会先请你确认。",
    hint: "看不懂这句。发 /help 看指令。",
    usage: "用法：{1}",
    phones: "手机",
    no_phones: "尚未有手机连上 Bageo。",
    mode_ai: "AI 接听",
    mode_normal: "普通手机",
    offline: "离线",
    busy_line: "通话中",
    live: "进行中的通话：{1}",
    calls_head: "通话记录",
    no_calls: "没有符合的通话。",
    hidden: "未显示号码",
    no_summary: "（还没有摘要）",
    summary: "摘要",
    transcript: "逐字稿节选",
    open: "在控制台打开",
    tasks_head: "待处理事项",
    no_tasks: "目前没有待处理事项。",
    tasks_how: "/confirm # 同意，/ignore # 忽略",
    errands_head: "AI 代打",
    no_errands: "还没有 AI 代打的电话。",
    contacts_head: "联系人",
    no_contacts: "没有符合的联系人。",
    started: "AI 代打 {1}：{2}",
    cancelled: "已停止：{1}",
    said: "已转告 AI。",
    answered: "你的回答已交给 AI。",
    mode_done: "{1}：{2}",
    mode_failed: "{1} 没有切换：{2}",
    mode_why: ["手机离线", "App 不支持切换", "手机通话中", "手机未回应"],
    ask_errand: "让 AI 打给 {1}：\n{2}",
    ask_mode: "把 {1} 切到“{2}”？",
    ask_confirm: "同意这件待处理事项？\n{1}",
    ask_ignore: "忽略这件待处理事项？\n{1}",
    ask_say: "让 AI 在通话中说：\n“{1}”？",
    ask_answer: "这样回答 AI 的问题：\n“{1}”？",
    confirm_how: "2 分钟内回 1 执行、2 取消（{1}）。",
    yes: "执行",
    no: "取消",
    use_button: "请按卡片上的按钮回复。",
    finish_first: "请先处理前一张（回复 1 或 2）。",
    expired: "确认已失效，请重新操作。",
    e_decided: "这件待处理事项已处理过。",
    dropped: "已取消。",
    too_many: "每小时上限 {1} 通，请稍后再试或改用控制台。",
    question: "正在打给 {1} 的 AI 问你：\n{2}",
    question_how: "{1} 秒内点选答案，或回复这条消息。",
    untranslated: "原文",
    closed: "已超时，AI 已继续通话。",
    not_found: "找不到“{1}”，请用 /calls、/tasks 或 /errands 查编号。",
    no_contact: "找不到“{1}”。",
    many_contacts: "找到多位联系人：{1}，请提供号码或全名。",
    failed: "没有成功（{1}）。",
    e_bad_number: "号码格式无法拨打。",
    e_not_allowed: "紧急、短码和增值付费号码一律不拨。",
    e_no_phone: "目前没有可拨打的 AI 模式手机。",
    e_no_sim: "找不到符合此号码国家的 SIM 卡。",
    e_no_task: "请说明要代打的事项。",
    e_too_long: "内容太长了。",
    e_not_on_call: "这通电话已不在线上。",
    e_nothing_to_answer: "现在没有 AI 代打在等你回复。发 /help 看指令。",
    e_busy: "这通 AI 代打还在进行中。",
    list_blocked: "已加入黑名单：{1}",
    list_stall: "已加入拖延名单：{1}",
    list_white: "已加入白名单：{1}",
    list_unblocked: "已移出名单：{1}",
};

const JA: Words = Words {
    menu: [
        ("", "コマンド一覧"),
        ("", "Bageo とスマホの状態"),
        ("[件数] [日付] [種類] [検索語]", "最近の通話"),
        ("<#>", "1 件の通話を見る"),
        ("", "判断待ちの用件"),
        ("<#>", "用件を承認"),
        ("<#>", "用件を無視"),
        ("<番号か連絡先> <してほしいこと>", "AI に電話をかけてもらう"),
        ("", "AI 代理電話とその結果"),
        ("[#]", "AI 代理電話を止める"),
        ("[#] <内容>", "通話中の AI に伝える"),
        ("<内容>", "AI からの質問に答える"),
        ("<スマホ> ai|normal", "応答モードを切り替え"),
        ("<名前>", "連絡先を探す"),
        ("<番号> [名前/理由]", "着信拒否リストに追加"),
        ("<番号> [名前/メモ]", "引き延ばしリストに追加"),
        ("<番号> [名前/メモ]", "ホワイトリストに追加"),
        ("<番号>", "着信拒否・引き延ばしを解除"),
    ],
    help_head: "コマンド：",
    help_more: "全コマンド：https://github.com/h4lo-void/bageo-call/blob/main/docs/en/CHAT_COMMANDS.md",
    help_free: "普通に書いても操作できます（例：「昨日だれから電話があった？」）。重要な操作は確認します。",
    hint: "よくわかりませんでした。/help でコマンドを確認してください。",
    usage: "使い方：{1}",
    phones: "スマホ",
    no_phones: "Bageo に接続しているスマホはありません。",
    mode_ai: "AI が応答",
    mode_normal: "通常の電話",
    offline: "オフライン",
    busy_line: "通話中",
    live: "通話中の電話：{1}",
    calls_head: "通話履歴",
    no_calls: "該当する通話はありません。",
    hidden: "非通知",
    no_summary: "（要約はまだありません）",
    summary: "要約",
    transcript: "文字起こし（抜粋）",
    open: "コンソールで開く",
    tasks_head: "判断待ちの用件",
    no_tasks: "判断待ちの用件はありません。",
    tasks_how: "/confirm # で承認、/ignore # で無視",
    errands_head: "AI 代理電話",
    no_errands: "AI 代理電話はまだありません。",
    contacts_head: "連絡先",
    no_contacts: "該当する連絡先はありません。",
    started: "{1} への AI 代理電話：{2}",
    cancelled: "止めました：{1}",
    said: "AI に伝えました。",
    answered: "回答を AI に渡しました。",
    mode_done: "{1}：{2}",
    mode_failed: "{1} は切り替わりませんでした：{2}",
    mode_why: ["スマホがオフライン", "アプリ非対応", "通話中", "スマホが応答しません"],
    ask_errand: "AI が {1} に電話して：\n{2}",
    ask_mode: "{1} を「{2}」に切り替えますか？",
    ask_confirm: "この用件を承認しますか？\n{1}",
    ask_ignore: "この用件を無視しますか？\n{1}",
    ask_say: "通話中の AI にこう伝えますか：\n「{1}」",
    ask_answer: "AI の質問にこう答えますか：\n「{1}」",
    confirm_how: "2 分以内に 1 で実行、2 で取消（{1}）。",
    yes: "実行",
    no: "取り消し",
    use_button: "カードのボタンで答えてください。",
    finish_first: "先に、待っているカードを済ませてください（1 か 2 で返信）。",
    expired: "確認の期限が切れました。やり直してください。",
    e_decided: "この用件は処理済みです。",
    dropped: "取り消しました。",
    too_many: "1 時間の上限（{1} 件）に達しました。後ほど試すかコンソールを使ってください。",
    question: "{1} に電話中の AI からの質問：\n{2}",
    question_how: "{1} 秒以内に答えを選ぶか、このメッセージに返信してください。",
    untranslated: "原文",
    closed: "時間切れのため、AI が通話を続けました。",
    not_found: "「{1}」が見つかりません。/calls、/tasks、/errands で番号を確認してください。",
    no_contact: "「{1}」が見つかりません。",
    many_contacts: "複数の候補があります：{1}。番号かフルネームを入力してください。",
    failed: "できませんでした（{1}）。",
    e_bad_number: "発信できない番号です。",
    e_not_allowed: "緊急番号、短縮番号、有料番号には発信しません。",
    e_no_phone: "発信できる AI モードのスマホが未接続です。",
    e_no_sim: "この国の SIM を持つ接続中スマホがありません。",
    e_no_task: "通話でしてほしいことを入力してください。",
    e_too_long: "内容が長すぎます。",
    e_not_on_call: "その通話はもう終了しています。",
    e_nothing_to_answer: "いま返事を待っている AI 代理電話はありません。/help でコマンドを確認してください。",
    e_busy: "その AI 代理電話はまだ進行中です。",
    list_blocked: "着信拒否リストに追加しました：{1}",
    list_stall: "引き延ばしリストに追加しました：{1}",
    list_white: "ホワイトリストに追加しました：{1}",
    list_unblocked: "リストから削除しました：{1}",
};

const KO: Words = Words {
    menu: [
        ("", "명령어 목록"),
        ("", "Bageo 및 휴대폰 상태"),
        ("[개수] [날짜] [필터] [검색어]", "최근 통화"),
        ("<#>", "통화 상세 보기"),
        ("", "대기 중인 할 일"),
        ("<#>", "할 일 승인"),
        ("<#>", "할 일 무시"),
        ("<번호 또는 연락처> <할 일>", "AI가 대신 전화하게 하기"),
        ("", "AI 대리 전화와 결과"),
        ("[#]", "AI 대리 전화 중지"),
        ("[#] <내용>", "통화 중인 AI에게 전달"),
        ("<내용>", "AI의 질문에 답하기"),
        ("<휴대폰> ai|normal", "응답 모드 전환"),
        ("<이름>", "연락처 찾기"),
        ("<번호> [이름/사유]", "차단 목록에 추가"),
        ("<번호> [이름/메모]", "시간 끌기 목록에 추가"),
        ("<번호> [이름/메모]", "화이트리스트에 추가"),
        ("<번호>", "차단·시간 끌기 해제"),
    ],
    help_head: "명령어:",
    help_more: "전체 명령어: https://github.com/h4lo-void/bageo-call/blob/main/docs/en/CHAT_COMMANDS.md",
    help_free: "그냥 말로 입력해도 됩니다(예: “어제 누가 전화했어?”). 주요 작업은 먼저 확인합니다.",
    hint: "이해하지 못했어요. /help 로 명령어를 확인하세요.",
    usage: "사용법: {1}",
    phones: "휴대폰",
    no_phones: "Bageo에 연결된 휴대폰이 없습니다.",
    mode_ai: "AI 응답",
    mode_normal: "일반 휴대폰",
    offline: "오프라인",
    busy_line: "통화 중",
    live: "진행 중인 통화: {1}",
    calls_head: "통화 기록",
    no_calls: "해당하는 통화가 없습니다.",
    hidden: "발신번호 표시 제한",
    no_summary: "(아직 요약 없음)",
    summary: "요약",
    transcript: "녹취록 일부",
    open: "콘솔에서 열기",
    tasks_head: "대기 중인 할 일",
    no_tasks: "대기 중인 할 일이 없습니다.",
    tasks_how: "/confirm # 승인, /ignore # 무시",
    errands_head: "AI 대리 전화",
    no_errands: "아직 AI 대리 전화가 없습니다.",
    contacts_head: "연락처",
    no_contacts: "해당하는 연락처가 없습니다.",
    started: "{1}에게 AI 대리 전화: {2}",
    cancelled: "중지함: {1}",
    said: "AI에게 전달했습니다.",
    answered: "답을 AI에게 전달했습니다.",
    mode_done: "{1}: {2}",
    mode_failed: "{1} 전환 안 됨: {2}",
    mode_why: ["휴대폰이 오프라인", "앱 미지원", "통화 중", "휴대폰 응답 없음"],
    ask_errand: "AI가 {1}에게 전화해서:\n{2}",
    ask_mode: "{1}을(를) “{2}”(으)로 전환할까요?",
    ask_confirm: "이 할 일을 승인할까요?\n{1}",
    ask_ignore: "이 할 일을 무시할까요?\n{1}",
    ask_say: "통화 중인 AI에게 이렇게 전할까요?\n“{1}”",
    ask_answer: "AI의 질문에 이렇게 답할까요?\n“{1}”",
    confirm_how: "2분 안에 1(실행), 2(취소)로 답하세요({1}).",
    yes: "실행",
    no: "취소",
    use_button: "카드의 버튼으로 답해 주세요.",
    finish_first: "먼저 기다리고 있는 카드를 처리해 주세요(1 또는 2로 답하기).",
    expired: "확인이 만료되었습니다. 다시 시도하세요.",
    e_decided: "이미 처리된 할 일입니다.",
    dropped: "취소했습니다.",
    too_many: "시간당 한도({1}통)에 도달했습니다. 나중에 다시 시도하거나 콘솔을 이용하세요.",
    question: "{1}에게 전화 중인 AI의 질문:\n{2}",
    question_how: "{1}초 안에 답을 고르거나 이 메시지에 답장하세요.",
    untranslated: "원문",
    closed: "시간이 초과되어 AI가 통화를 이어갔습니다.",
    not_found: "“{1}”을(를) 찾을 수 없습니다. /calls, /tasks, /errands 에서 번호를 확인하세요.",
    no_contact: "“{1}”을(를) 찾을 수 없습니다.",
    many_contacts: "여러 연락처가 있습니다: {1}. 번호나 전체 이름을 입력하세요.",
    failed: "실패했습니다({1}).",
    e_bad_number: "걸 수 없는 번호입니다.",
    e_not_allowed: "긴급 번호, 단축 번호, 유료 번호에는 걸지 않습니다.",
    e_no_phone: "연결된 AI 모드 휴대폰이 없습니다.",
    e_no_sim: "이 국가의 SIM이 있는 연결된 휴대폰이 없습니다.",
    e_no_task: "통화로 처리할 내용을 입력하세요.",
    e_too_long: "내용이 너무 깁니다.",
    e_not_on_call: "해당 통화는 종료되었습니다.",
    e_nothing_to_answer: "지금 답을 기다리는 AI 대리 전화가 없어요. /help 로 명령어를 확인하세요.",
    e_busy: "그 AI 대리 전화는 아직 진행 중입니다.",
    list_blocked: "차단 목록에 추가했습니다: {1}",
    list_stall: "시간 끌기 목록에 추가했습니다: {1}",
    list_white: "화이트리스트에 추가했습니다: {1}",
    list_unblocked: "목록에서 제거했습니다: {1}",
};

const ES: Words = Words {
    menu: [
        ("", "Lista de comandos"),
        ("", "Estado de Bageo y teléfonos"),
        ("[n] [fecha] [filtro] [palabra]", "Llamadas recientes"),
        ("<#>", "Ver una llamada"),
        ("", "Pendientes"),
        ("<#>", "Aceptar un pendiente"),
        ("<#>", "Ignorar un pendiente"),
        ("<número o contacto> <qué hay que hacer>", "Que la IA haga una llamada por ti"),
        ("", "Llamadas de la IA y sus resultados"),
        ("[#]", "Detener una llamada de la IA"),
        ("[#] <texto>", "Decirle algo a la IA durante su llamada"),
        ("<texto>", "Responder la pregunta de la IA"),
        ("<teléfono> ai|normal", "Cambiar modo de respuesta"),
        ("<nombre>", "Buscar un contacto"),
        ("<número> [nombre/motivo]", "Añadir a la lista negra"),
        ("<número> [nombre/nota]", "Añadir a la lista para entretener"),
        ("<número> [nombre/nota]", "Añadir a la lista blanca"),
        ("<número>", "Quitar de la lista negra / para entretener"),
    ],
    help_head: "Comandos:",
    help_more: "Todos los comandos: https://github.com/h4lo-void/bageo-call/blob/main/docs/en/CHAT_COMMANDS.md",
    help_free: "También puedes escribir lo que necesitas (p. ej. «¿quién llamó ayer?»). Las acciones clave piden confirmación.",
    hint: "No lo entendí. Envía /help para ver los comandos.",
    usage: "Uso: {1}",
    phones: "Teléfonos",
    no_phones: "Ningún teléfono conectado a Bageo.",
    mode_ai: "contesta la IA",
    mode_normal: "teléfono normal",
    offline: "sin conexión",
    busy_line: "en una llamada",
    live: "Llamadas en curso: {1}",
    calls_head: "Llamadas",
    no_calls: "Ninguna llamada coincide.",
    hidden: "Número oculto",
    no_summary: "(aún sin resumen)",
    summary: "Resumen",
    transcript: "Transcripción (extracto)",
    open: "Abrir en la consola",
    tasks_head: "Pendientes",
    no_tasks: "No hay pendientes.",
    tasks_how: "/confirm # para aceptar, /ignore # para ignorar",
    errands_head: "Llamadas de la IA",
    no_errands: "Todavía no hay llamadas de la IA.",
    contacts_head: "Contactos",
    no_contacts: "Ningún contacto coincide.",
    started: "Llamada de la IA a {1}: {2}",
    cancelled: "Detenida: {1}",
    said: "Enviado a la IA.",
    answered: "Tu respuesta llegó a la IA.",
    mode_done: "{1}: {2}",
    mode_failed: "{1} no cambió: {2}",
    mode_why: ["el teléfono está sin conexión", "la app no admite el cambio", "está en una llamada", "el teléfono no respondió"],
    ask_errand: "La IA llamará a {1} para:\n{2}",
    ask_mode: "¿Cambiar {1} a «{2}»?",
    ask_confirm: "¿Aceptar este pendiente?\n{1}",
    ask_ignore: "¿Ignorar este pendiente?\n{1}",
    ask_say: "¿Decirle a la IA en la llamada:\n“{1}”?",
    ask_answer: "¿Responder a la pregunta de la IA:\n“{1}”?",
    confirm_how: "Responde 1 para seguir o 2 para descartar ({1}, 2 min).",
    yes: "Adelante",
    no: "Descartar",
    use_button: "Responde con el botón de la tarjeta.",
    finish_first: "Termina primero la tarjeta que ya espera (responde 1 o 2).",
    expired: "Confirmación caducada. Envía el comando otra vez.",
    e_decided: "Ese pendiente ya se decidió.",
    dropped: "Descartado.",
    too_many: "Límite por hora ({1}) alcanzado. Inténtalo luego o usa la consola.",
    question: "La IA que llama a {1} te pregunta:\n{2}",
    question_how: "Toca una respuesta o responde a este mensaje en {1} segundos.",
    untranslated: "Original",
    closed: "Tiempo agotado; la IA continuó.",
    not_found: "No se encontró «{1}». Revisa el número en /calls, /tasks o /errands.",
    no_contact: "No se encontró «{1}».",
    many_contacts: "Varios contactos coinciden: {1}. Escribe el número o nombre completo.",
    failed: "No funcionó ({1}).",
    e_bad_number: "Número no válido.",
    e_not_allowed: "Nunca se marcan números de emergencia, cortos ni de tarificación especial.",
    e_no_phone: "No hay ningún teléfono en modo IA conectado.",
    e_no_sim: "Ningún teléfono conectado tiene SIM de ese país.",
    e_no_task: "Indica qué debe hacer la IA.",
    e_too_long: "Ese texto es demasiado largo.",
    e_not_on_call: "Esa llamada ya no está activa.",
    e_nothing_to_answer: "Ahora no hay ninguna llamada de la IA esperando tu respuesta. Envía /help para ver los comandos.",
    e_busy: "Esa llamada de la IA sigue en curso.",
    list_blocked: "Añadido a la lista negra: {1}",
    list_stall: "Añadido a la lista para entretener: {1}",
    list_white: "Añadido a la lista blanca: {1}",
    list_unblocked: "Quitado de la lista: {1}",
};

const FR: Words = Words {
    menu: [
        ("", "Liste des commandes"),
        ("", "État de Bageo et des téléphones"),
        ("[n] [date] [filtre] [mot]", "Appels récents"),
        ("<#>", "Voir un appel"),
        ("", "Tâches en attente"),
        ("<#>", "Accepter une tâche"),
        ("<#>", "Ignorer une tâche"),
        ("<numéro ou contact> <ce qu'il faut obtenir>", "Faire passer un appel par l'IA"),
        ("", "Appels de l'IA et résultats"),
        ("[#]", "Arrêter un appel de l'IA"),
        ("[#] <texte>", "Dire quelque chose à l'IA pendant son appel"),
        ("<texte>", "Répondre à la question de l'IA"),
        ("<téléphone> ai|normal", "Changer de mode de réponse"),
        ("<nom>", "Chercher un contact"),
        ("<numéro> [nom/motif]", "Ajouter à la liste noire"),
        ("<numéro> [nom/note]", "Ajouter à la liste « Les faire parler »"),
        ("<numéro> [nom/note]", "Ajouter à la liste blanche"),
        ("<numéro>", "Retirer de la liste noire / « Les faire parler »"),
    ],
    help_head: "Commandes :",
    help_more: "Toutes les commandes : https://github.com/h4lo-void/bageo-call/blob/main/docs/en/CHAT_COMMANDS.md",
    help_free: "Vous pouvez aussi écrire directement (ex. « qui a appelé hier ? »). Les actions clés demandent confirmation.",
    hint: "Je n'ai pas compris. Envoyez /help pour les commandes.",
    usage: "Utilisation : {1}",
    phones: "Téléphones",
    no_phones: "Aucun téléphone connecté à Bageo.",
    mode_ai: "l'IA répond",
    mode_normal: "téléphone normal",
    offline: "hors ligne",
    busy_line: "en appel",
    live: "Appels en cours : {1}",
    calls_head: "Appels",
    no_calls: "Aucun appel ne correspond.",
    hidden: "Numéro masqué",
    no_summary: "(pas encore de résumé)",
    summary: "Résumé",
    transcript: "Transcription (extrait)",
    open: "Ouvrir dans la console",
    tasks_head: "Tâches en attente",
    no_tasks: "Aucune tâche en attente.",
    tasks_how: "/confirm # pour accepter, /ignore # pour ignorer",
    errands_head: "Appels de l'IA",
    no_errands: "Pas encore d'appel de l'IA.",
    contacts_head: "Contacts",
    no_contacts: "Aucun contact ne correspond.",
    started: "Appel de l'IA à {1} : {2}",
    cancelled: "Arrêté : {1}",
    said: "Transmis à l'IA.",
    answered: "Votre réponse a été transmise à l'IA.",
    mode_done: "{1} : {2}",
    mode_failed: "{1} n'a pas changé : {2}",
    mode_why: ["le téléphone est hors ligne", "l'appli ne gère pas le changement", "il est en appel", "le téléphone n'a pas répondu"],
    ask_errand: "L'IA appellera {1} pour :\n{2}",
    ask_mode: "Passer {1} en « {2} » ?",
    ask_confirm: "Accepter cette tâche ?\n{1}",
    ask_ignore: "Ignorer cette tâche ?\n{1}",
    ask_say: "Dire à l'IA pendant l'appel :\n« {1} » ?",
    ask_answer: "Répondre à la question de l'IA :\n« {1} » ?",
    confirm_how: "Répondez 1 pour lancer ou 2 pour abandonner ({1}, 2 min).",
    yes: "Lancer",
    no: "Abandonner",
    use_button: "Répondez avec le bouton de la carte.",
    finish_first: "Traitez d'abord la carte déjà en attente (répondez 1 ou 2).",
    expired: "Confirmation expirée. Renvoyez la commande.",
    e_decided: "Cette tâche a déjà été traitée.",
    dropped: "Abandonné.",
    too_many: "Limite horaire ({1}) atteinte. Réessayez plus tard ou utilisez la console.",
    question: "L'IA qui appelle {1} vous demande :\n{2}",
    question_how: "Touchez une réponse ou répondez à ce message dans les {1} secondes.",
    untranslated: "Original",
    closed: "Délai dépassé ; l'IA a continué.",
    not_found: "« {1} » introuvable. Vérifiez le numéro dans /calls, /tasks ou /errands.",
    no_contact: "« {1} » introuvable.",
    many_contacts: "Plusieurs contacts correspondent : {1}. Indiquez le numéro ou le nom complet.",
    failed: "Ça n'a pas marché ({1}).",
    e_bad_number: "Numéro invalide.",
    e_not_allowed: "Les numéros d'urgence, courts et surtaxés ne sont jamais composés.",
    e_no_phone: "Aucun téléphone en mode IA connecté.",
    e_no_sim: "Aucun téléphone connecté n'a de SIM pour ce pays.",
    e_no_task: "Indiquez ce que l'IA doit faire.",
    e_too_long: "Ce texte est trop long.",
    e_not_on_call: "Cet appel n'est plus en ligne.",
    e_nothing_to_answer: "Aucun appel de l'IA n'attend votre réponse. Envoyez /help pour les commandes.",
    e_busy: "Cet appel de l'IA est encore en cours.",
    list_blocked: "Ajouté à la liste noire : {1}",
    list_stall: "Ajouté à la liste « Les faire parler » : {1}",
    list_white: "Ajouté à la liste blanche : {1}",
    list_unblocked: "Retiré de la liste : {1}",
};

const DE: Words = Words {
    menu: [
        ("", "Befehle anzeigen"),
        ("", "Bageo- und Telefonstatus"),
        ("[Anz.] [Datum] [Filter] [Suchwort]", "Letzte Anrufe"),
        ("<#>", "Einen Anruf ansehen"),
        ("", "Offene Aufgaben"),
        ("<#>", "Aufgabe annehmen"),
        ("<#>", "Aufgabe ignorieren"),
        ("<Nummer oder Kontakt> <was erledigt werden soll>", "Die KI für dich anrufen lassen"),
        ("", "KI-Anrufe und Ergebnisse"),
        ("[#]", "KI-Anruf abbrechen"),
        ("[#] <Text>", "Der KI während des Anrufs etwas sagen"),
        ("<Text>", "Die Frage der KI beantworten"),
        ("<Telefon> ai|normal", "Antwortmodus wechseln"),
        ("<Name>", "Kontakt suchen"),
        ("<Nummer> [Name/Grund]", "Zur Sperrliste hinzufügen"),
        ("<Nummer> [Name/Notiz]", "Zur Hinhalteliste hinzufügen"),
        ("<Nummer> [Name/Notiz]", "Zur Whitelist hinzufügen"),
        ("<Nummer>", "Von Sperr-/Hinhalteliste entfernen"),
    ],
    help_head: "Befehle:",
    help_more: "Alle Befehle: https://github.com/h4lo-void/bageo-call/blob/main/docs/en/CHAT_COMMANDS.md",
    help_free: "Du kannst auch direkt schreiben (z. B. „wer hat gestern angerufen?“). Wichtige Aktionen fragen vorher nach.",
    hint: "Das habe ich nicht verstanden. /help zeigt die Befehle.",
    usage: "Verwendung: {1}",
    phones: "Telefone",
    no_phones: "Kein Telefon mit Bageo verbunden.",
    mode_ai: "KI nimmt ab",
    mode_normal: "normales Telefon",
    offline: "offline",
    busy_line: "im Gespräch",
    live: "Laufende Anrufe: {1}",
    calls_head: "Anrufe",
    no_calls: "Keine passenden Anrufe.",
    hidden: "Unterdrückte Nummer",
    no_summary: "(noch keine Zusammenfassung)",
    summary: "Zusammenfassung",
    transcript: "Transkript (Auszug)",
    open: "In der Konsole öffnen",
    tasks_head: "Offene Aufgaben",
    no_tasks: "Keine offenen Aufgaben.",
    tasks_how: "/confirm # zum Annehmen, /ignore # zum Ignorieren",
    errands_head: "KI-Anrufe",
    no_errands: "Noch keine KI-Anrufe.",
    contacts_head: "Kontakte",
    no_contacts: "Kein passender Kontakt.",
    started: "KI-Anruf an {1}: {2}",
    cancelled: "Abgebrochen: {1}",
    said: "An die KI weitergegeben.",
    answered: "Deine Antwort ging an die KI.",
    mode_done: "{1}: {2}",
    mode_failed: "{1} wurde nicht umgeschaltet: {2}",
    mode_why: ["das Telefon ist offline", "App unterstützt keinen Wechsel", "es ist im Gespräch", "Telefon hat nicht geantwortet"],
    ask_errand: "Die KI ruft {1} an, um:\n{2}",
    ask_mode: "{1} auf „{2}“ umschalten?",
    ask_confirm: "Diese Aufgabe annehmen?\n{1}",
    ask_ignore: "Diese Aufgabe ignorieren?\n{1}",
    ask_say: "Der KI im Gespräch sagen:\n„{1}“?",
    ask_answer: "Die Frage der KI so beantworten:\n„{1}“?",
    confirm_how: "In 2 Min. mit 1 ausführen oder 2 verwerfen ({1}).",
    yes: "Ausführen",
    no: "Verwerfen",
    use_button: "Antworte mit dem Knopf der Karte.",
    finish_first: "Erledige zuerst die wartende Karte (antworte 1 oder 2).",
    expired: "Bestätigung abgelaufen. Befehl erneut senden.",
    e_decided: "Diese Aufgabe wurde schon erledigt.",
    dropped: "Verworfen.",
    too_many: "Stundenlimit ({1}) erreicht. Später versuchen oder Konsole nutzen.",
    question: "Die KI im Gespräch mit {1} fragt dich:\n{2}",
    question_how: "Tippe innerhalb von {1} Sekunden auf eine Antwort oder antworte auf diese Nachricht.",
    untranslated: "Original",
    closed: "Zeit abgelaufen; die KI hat weitergemacht.",
    not_found: "„{1}“ nicht gefunden. Prüfe die Nummer in /calls, /tasks oder /errands.",
    no_contact: "„{1}“ nicht gefunden.",
    many_contacts: "Mehrere Treffer: {1}. Nummer oder vollen Namen eingeben.",
    failed: "Hat nicht geklappt ({1}).",
    e_bad_number: "Ungültige Nummer.",
    e_not_allowed: "Notruf-, Kurz- und Mehrwertnummern werden nie gewählt.",
    e_no_phone: "Kein Telefon im KI-Modus verbunden.",
    e_no_sim: "Kein verbundenes Telefon hat eine SIM für dieses Land.",
    e_no_task: "Gib an, was die KI erledigen soll.",
    e_too_long: "Der Text ist zu lang.",
    e_not_on_call: "Dieser Anruf ist nicht mehr aktiv.",
    e_nothing_to_answer: "Gerade wartet kein KI-Anruf auf deine Antwort. /help zeigt die Befehle.",
    e_busy: "Dieser KI-Anruf läuft noch.",
    list_blocked: "Zur Sperrliste hinzugefügt: {1}",
    list_stall: "Zur Hinhalteliste hinzugefügt: {1}",
    list_white: "Zur Whitelist hinzugefügt: {1}",
    list_unblocked: "Von der Liste entfernt: {1}",
};

const PT: Words = Words {
    menu: [
        ("", "Lista de comandos"),
        ("", "Estado do Bageo e celulares"),
        ("[n] [data] [filtro] [palavra]", "Ligações recentes"),
        ("<#>", "Ver uma ligação"),
        ("", "Pendências"),
        ("<#>", "Aceitar uma pendência"),
        ("<#>", "Ignorar uma pendência"),
        ("<número ou contato> <o que resolver>", "Fazer a IA ligar por você"),
        ("", "Ligações da IA e resultados"),
        ("[#]", "Parar uma ligação da IA"),
        ("[#] <texto>", "Dizer algo à IA durante a ligação"),
        ("<texto>", "Responder à pergunta da IA"),
        ("<celular> ai|normal", "Trocar modo de atendimento"),
        ("<nome>", "Procurar um contato"),
        ("<número> [nome/motivo]", "Adicionar à lista de bloqueio"),
        ("<número> [nome/nota]", "Adicionar à lista para manter falando"),
        ("<número> [nome/nota]", "Adicionar à lista branca"),
        ("<número>", "Remover da lista de bloqueio / para manter falando"),
    ],
    help_head: "Comandos:",
    help_more: "Todos os comandos: https://github.com/h4lo-void/bageo-call/blob/main/docs/en/CHAT_COMMANDS.md",
    help_free: "Você também pode escrever o que precisa (ex.: “quem ligou ontem?”). Ações importantes pedem confirmação.",
    hint: "Não entendi. Envie /help para ver os comandos.",
    usage: "Uso: {1}",
    phones: "Celulares",
    no_phones: "Nenhum celular conectado ao Bageo.",
    mode_ai: "a IA atende",
    mode_normal: "celular normal",
    offline: "offline",
    busy_line: "em ligação",
    live: "Ligações em andamento: {1}",
    calls_head: "Ligações",
    no_calls: "Nenhuma ligação corresponde.",
    hidden: "Número oculto",
    no_summary: "(ainda sem resumo)",
    summary: "Resumo",
    transcript: "Transcrição (trecho)",
    open: "Abrir no console",
    tasks_head: "Pendências",
    no_tasks: "Nenhuma pendência.",
    tasks_how: "/confirm # para aceitar, /ignore # para ignorar",
    errands_head: "Ligações da IA",
    no_errands: "Ainda não há ligações da IA.",
    contacts_head: "Contatos",
    no_contacts: "Nenhum contato corresponde.",
    started: "Ligação da IA para {1}: {2}",
    cancelled: "Parada: {1}",
    said: "Enviado para a IA.",
    answered: "Sua resposta foi para a IA.",
    mode_done: "{1}: {2}",
    mode_failed: "{1} não trocou: {2}",
    mode_why: ["o celular está offline", "o app não suporta a troca", "está em ligação", "o celular não respondeu"],
    ask_errand: "A IA vai ligar para {1} para:\n{2}",
    ask_mode: "Trocar {1} para “{2}”?",
    ask_confirm: "Aceitar esta pendência?\n{1}",
    ask_ignore: "Ignorar esta pendência?\n{1}",
    ask_say: "Dizer à IA na ligação:\n“{1}”?",
    ask_answer: "Responder à pergunta da IA:\n“{1}”?",
    confirm_how: "Responda 1 para seguir ou 2 para descartar ({1}, 2 min).",
    yes: "Seguir",
    no: "Descartar",
    use_button: "Responda com o botão do cartão.",
    finish_first: "Resolva primeiro o cartão que já espera (responda 1 ou 2).",
    expired: "Confirmação expirada. Envie o comando novamente.",
    e_decided: "Essa pendência já foi decidida.",
    dropped: "Descartado.",
    too_many: "Limite por hora ({1}) atingido. Tente depois ou use o console.",
    question: "A IA que está ligando para {1} pergunta:\n{2}",
    question_how: "Toque numa resposta ou responda a esta mensagem em até {1} segundos.",
    untranslated: "Original",
    closed: "Tempo esgotado; a IA continuou.",
    not_found: "“{1}” não encontrado. Verifique o número em /calls, /tasks ou /errands.",
    no_contact: "“{1}” não encontrado.",
    many_contacts: "Vários contatos correspondem: {1}. Informe o número ou nome completo.",
    failed: "Não deu certo ({1}).",
    e_bad_number: "Número inválido.",
    e_not_allowed: "Números de emergência, curtos e de tarifa especial nunca são discados.",
    e_no_phone: "Nenhum celular no modo IA conectado.",
    e_no_sim: "Nenhum celular conectado tem chip desse país.",
    e_no_task: "Informe o que a IA deve fazer.",
    e_too_long: "Esse texto é longo demais.",
    e_not_on_call: "Essa ligação não está mais ativa.",
    e_nothing_to_answer: "Nenhuma ligação da IA está esperando sua resposta agora. Envie /help para ver os comandos.",
    e_busy: "Essa ligação da IA ainda está em andamento.",
    list_blocked: "Adicionado à lista de bloqueio: {1}",
    list_stall: "Adicionado à lista para manter falando: {1}",
    list_white: "Adicionado à lista branca: {1}",
    list_unblocked: "Removido da lista: {1}",
};

