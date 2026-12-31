// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

//! An appointment or a table made, moved or cancelled just as the owner asked, with nothing
//! added: that is what they sent the call for, and nobody has to ask them again. (Of 61
//! calls that had got it, 29 told the owner that the AI had agreed without their yes.)
//!
//! Whether it is so is the program's to say, on the call and after it: the errand is nothing
//! but that ([`super::universal::UniversalBrief::visit`]), the day and the hour are the ones
//! asked for, nobody named money, a deposit or a condition, and nothing was left to choose.
//! What cannot be told is not as asked, and goes to the owner as every offer does.

use chrono::{NaiveDateTime, NaiveTime};
use serde_json::Value;

use super::call_days::{CallPlace, DayRead};
use super::offer_reply::{number_words, other_terms};
use super::universal::{
    ai_may_decide, event_day, evidence, has_words, money_mentions, charge_words, names_term, numbers_in, owner_took, parse_local, says_hour, side_of, unread_time_limit, without_no_charge, CommitState, LimitRule, Proposal, Side, UniversalBrief, VerifyCtx,
    Visit, VisitKind, MILLI,
};
use crate::agreed::{named_beside_a_yes, names_beyond_there, names_hour_there};
use crate::appointments::said_day;
use crate::locale::{notify_lang, Lang};

/// The call as far as it has gone.
pub(super) struct Heard<'a> {
    pub place: &'a CallPlace,
    /// What was said in order; true: by the other side.
    pub lines: &'a [(bool, &'a str)],
    /// What the owner answered and typed on the call, and the questions they answered.
    pub said: &'a [String],
    pub answered: &'a [String],
    pub lang: Lang,
}

/// It counts only once they have looked, or called back.
const NOT_FINAL: &[&str] = &[
    "先幫您保留", "先幫你保留", "先帮您保留", "先帮你保留", "先保留", "暫時保留", "暂时保留", "暫時幫", "暂时帮", "再打來確認", "再打来确认", "再打給您確認", "再打给您确认", "再跟您確認", "再跟你確認", "再跟您确认", "再回電", "再回电", "再回覆您", "再回复您", "等我們回電", "等我们回电", "等我們確認", "等我们确认", "等我們通知", "等我们通知", "才算數", "才算数", "才算成立", "候補", "候补", "還不確定", "还不确定",
    "仮予約", "仮押さえ", "折り返し", "改めてご連絡", "確定ではありません", "確定ではございません", "キャンセル待ち", "確認してからご連絡", "가예약", "다시 연락드", "다시 전화드", "연락드려야 확정", "확정은 아니", "확인 후 연락", "대기자", "대기로",
    "call you back", "call back to confirm", "get back to you", "will confirm later", "to be confirmed", "not final", "provisional", "provisionally", "tentative", "tentatively", "pencil you in", "pencilled in", "waiting list", "waitlist", "subject to", "le llamaremos", "te llamaremos", "lo llamamos para confirmar", "le confirmaremos", "te confirmaremos", "provisional", "por confirmar", "lista de espera",
    "on vous rappelle", "nous vous rappellerons", "je vous rappelle", "vous confirmera", "provisoire", "sous réserve", "liste d'attente", "rufen sie zurück", "rufe sie zurück", "rufen zurück", "melden uns", "melde mich", "vorläufig", "unter vorbehalt", "warteliste", "ligamos para confirmar", "ligo para confirmar", "retornamos", "provisório", "provisória", "a confirmar", "lista de espera",
    "la richiamiamo", "la richiamo", "richiameremo", "provvisori", "provvisoria", "provvisorio", "da confermare", "lista d'attesa", "bellen u terug", "bel u terug", "voorlopig", "onder voorbehoud", "wachtlijst", "โทรกลับไปยืนยัน", "โทรกลับเพื่อยืนยัน", "โทรยืนยันอีกที", "รอยืนยัน", "ยังไม่ยืนยัน", "คิวสำรอง", "สำรองไว้ก่อน",
    "gọi lại để xác nhận", "gọi lại xác nhận", "sẽ gọi lại", "giữ chỗ tạm", "tạm giữ", "danh sách chờ", "chờ xác nhận", "سنتصل بك", "بنتصل عليك", "نرجع نتصل", "نتصل بك للتأكيد", "مبدئي", "مبدئيا", "مبدئيًا", "قائمة الانتظار", "перезвоним", "перезвоню", "предварительно", "лист ожидания", "передзвонимо", "попередньо", "oddzwonimy", "wstępnie", "zavoláme zpět", "předběžně", "sizi arayacağız", "geçici olarak",
    "kami hubungi kembali", "daftar tunggu", "sementara",
];

/// To bring, or to be there in good time: no condition.
const PAPERS: &[&str] = &[
    "健保卡", "健保", "證件", "证件", "身分證", "身份證", "身份证", "雙證件", "提早到", "提前到", "早到", "提早", "提前", "病歷", "病历", "轉診", "转诊", "保険証", "身分証", "診察券", "紹介状", "分前", "早め", "신분증", "보험증", "보험카드", "일찍", "분 전", "진료의뢰서",
    "id", "identity", "identification", "passport", "insurance card", "health card", "referral", "early", "ahead of time", "beforehand", "documento", "documentos", "identificación", "dni", "tarjeta sanitaria", "tarjeta", "volante", "antes", "minutos antes", "pièce d'identité", "carte vitale", "carte d'identité", "ordonnance", "avance", "plus tôt", "versichertenkarte", "gesundheitskarte", "krankenkassenkarte", "ausweis", "überweisung", "früher", "vorher",
    "carteirinha", "documento com foto", "rg", "cartão", "tessera", "tessera sanitaria", "impegnativa", "prima", "identiteitsbewijs", "verzekeringspas", "legitimatie", "eerder", "van tevoren", "บัตรประชาชน", "บัตรประกัน", "มาก่อน", "ล่วงหน้า", "thẻ bảo hiểm", "căn cước", "chứng minh", "đến sớm", "trước", "الهوية", "بطاقة التأمين", "بطاقة", "قبل الموعد", "مبكرا", "مبكرًا", "паспорт", "полис", "пораньше", "заранее",
];

/// Somebody named money, a deposit or a charge in `text`.
fn costs(text: &str) -> bool {
    // 「1 月 1 日元旦」 is no yen, and "ten minutes in advance" no money ahead.
    let low = without_no_charge(text).replace("元旦", " ");
    let begins = |w: &str| low.match_indices(w).any(|(i, _)| !low[..i].chars().next_back().is_some_and(char::is_alphabetic));
    let charge = |w: &str| match w {
        "in advance" | "d'avance" => false,
        // Not "how do you feel".
        "fee" => has_words(&low, "fee") || has_words(&low, "fees"),
        w if w.is_ascii() || w.chars().any(|c| ('\u{C0}'..='\u{24F}').contains(&c)) => begins(w),
        w => low.contains(w),
    };
    !money_mentions(&low).is_empty() || charge_words().any(charge) || MORE_CHARGES.iter().any(|w| says(&low, w))
}

/// Beside the charges [`names_charge`] knows.
const MORE_CHARGES: &[&str] = &[
    "低消", "最低消費", "最低消费", "掛號費", "挂号费", "費用", "费用", "收費", "收费", "付費", "付费", "違約金", "违约金", "開瓶費", "最低料金", "料金", "費用が", "キャンセル料", "요금", "비용", "위약금", "최소 주문", "minimum spend", "minimum charge", "no-show", "prepay", "pay in advance", "paid in advance", "payer d'avance", "consumo mínimo", "seña", "penalización", "señal de", "cobramos", "cobra",
    "minimum de consommation", "pénalité", "payant", "mindestverzehr", "mindestumsatz", "ausfallhonorar", "ausfallgebühr", "kosten", "consumação mínima", "sinal de", "multa", "cobramos", "caparra", "acconto", "penale", "cauzione", "consumazione minima", "aanbetaling", "borg", "toeslag", "minimale besteding", "no-showkosten", "ขั้นต่ำ", "ค่าปรับ", "ค่าใช้จ่าย", "เรียกเก็บ", "phí", "đặt cọc", "cọc", "tối thiểu",
    "عربون", "رسوم", "الحد الأدنى", "غرامة", "تأمين مسترد", "предоплата", "предоплату", "залог", "депозит", "штраф", "завдаток", "передоплата", "zadatek", "zaliczka", "záloha", "zálohu", "kaucja", "kaparo", "depozito", "uang muka", "deposito", "handpenning", "depositum", "varausmaksu", "avans", "előleg", "foglaló", "προκαταβολή", "अग्रिम", "एडवांस", "অগ্রিম",
];

fn not_final(text: &str) -> bool {
    let low = text.to_lowercase();
    NOT_FINAL.iter().any(|w| says(&low, w))
}

/// `w` in `low`, also with the Arabic "and" written onto it.
fn says(low: &str, w: &str) -> bool {
    has_words(low, w) || (w.starts_with(|c| ('\u{620}'..='\u{64A}').contains(&c)) && has_words(low, &format!("و{w}")))
}

/// They said a number that may be another hour than that of `at`: "14 h or 16 h". Four or
/// more in one line are a telephone number read back.
fn may_name_another(text: &str, at: NaiveDateTime) -> bool {
    use chrono::{Datelike, Timelike};
    let known = [at.hour(), at.hour() % 12, if at.hour() % 12 == 0 { 12 } else { at.hour() % 12 }, at.minute(), at.day(), at.month()].map(u64::from);
    let mut said: Vec<u64> = numbers_in(text).into_iter().filter(|n| n % MILLI == 0).filter_map(|n| u64::try_from(n / MILLI).ok()).collect();
    // "Which one", "a seat".
    said.extend(number_words(&text.to_lowercase()).into_iter().filter(|n| *n > 1));
    said.retain(|n| (1..=24).contains(n));
    said.sort_unstable();
    said.dedup();
    said.len() < 4 && said.iter().any(|n| !known.contains(n))
}

/// All that `conditions` ties it to is a paper to bring or being there early.
fn only_papers(conditions: &str) -> bool {
    conditions.to_lowercase().replace("in advance", " early ").replace("d'avance", " avance ").split([';', '；', ',', '，', '、', '.', '。', '\n', '،']).filter(|c| c.chars().any(char::is_alphanumeric)).all(|c| PAPERS.iter().any(|w| has_words(c, w)) && !costs(c) && !names_term(c) && !not_final(c))
}

fn time_of(local: &str) -> Option<NaiveTime> {
    let local = local.trim();
    parse_local(local).map(|t| t.time()).or_else(|| NaiveTime::parse_from_str(local, "%H:%M").ok())
}

const HALF: &[&str] = &["半", "half", "media", "demie", "halb", "meia", "반", "ครึ่ง", "نص", "نصف", "والنصف", "rưỡi", "mezza", "половин", "половина"];

/// How the hour that was asked for stands to one that is offered.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Hour {
    /// It is that hour.
    Same,
    /// It is in what they asked for, and so are others.
    Within,
    Other,
}

fn hour_asked(b: &UniversalBrief, visit: &Visit, at: NaiveDateTime) -> Hour {
    let when = visit.when.to_lowercase();
    let part_of = |source: &str| {
        let source = source.trim().to_lowercase();
        !source.is_empty() && (when.contains(&source) || source.contains(&when))
    };
    let (mut set, mut windows, mut read) = (0, 0, false);
    for l in b.limits.iter().filter(|l| part_of(&l.source)) {
        match &l.kind {
            LimitRule::Time { local, window_end, .. } => {
                let Some(from) = time_of(local) else { return Hour::Other };
                let to = if window_end.trim().is_empty() { Some(from) } else { time_of(window_end) };
                let Some(to) = to else { return Hour::Other };
                let t = at.time();
                let within = if from <= to { from <= t && t <= to } else { t >= from || t <= to };
                read |= within;
                if from == to { set += 1 } else { windows += 1 }
            }
            // "After work": no one can say when that is. "This weekend" is a day.
            LimitRule::Text { .. } if !(unread_time_limit(l) && !l.source.chars().any(char::is_numeric) && super::call_days::names_weekend(&l.source)) => return Hour::Other,
            _ => {}
        }
    }
    if set + windows > 0 {
        return match read {
            false => Hour::Other,
            true if set == 1 && windows == 0 => Hour::Same,
            true => Hour::Within,
        };
    }
    // No hour was read from it: by their own words.
    use chrono::{Datelike, Timelike};
    let of_date = [at.day(), at.month(), at.year() as u32].map(|n| i128::from(n) * MILLI);
    let numbers: Vec<i128> = numbers_in(&visit.when).into_iter().filter(|n| !of_date.contains(n)).collect();
    let hours = [at.hour(), if at.hour() % 12 == 0 { 12 } else { at.hour() % 12 }].map(|h| i128::from(h) * MILLI);
    let minutes = i128::from(at.minute()) * MILLI;
    let half = HALF.iter().any(|w| has_words(&when, w));
    // "3:30" and "half past three" are no three o'clock.
    let minute = if at.minute() == 0 { !half && numbers.iter().all(|n| *n == 0 || hours.contains(n)) } else { numbers.contains(&minutes) || (half && at.minute() == 30) || crate::booking::names_time(&visit.when, at) };
    let named = numbers.iter().any(|n| hours.contains(n)) || crate::booking::names_time(&visit.when, at) || names_hour_there(&visit.when, at);
    let outside = said_day::outside_part(&visit.when, at.date(), at.time());
    if named {
        return if minute && !outside { Hour::Same } else { Hour::Other };
    }
    let another = !numbers.is_empty() || !number_words(&when).is_empty() || (crate::booking::may_name_an_hour(&visit.when, at) && !said_day::names_part(&visit.when));
    if another || outside { Hour::Other } else { Hour::Within }
}

/// `at` is when the owner wanted it: the day and the hour of the errand, or what they said
/// themselves on the call. Where they left it open ("tomorrow afternoon"), the other side
/// has to have named that one time and no other: a choice is the owner's.
fn time_fits(b: &UniversalBrief, visit: &Visit, h: &Heard<'_>, at: NaiveDateTime) -> bool {
    let names_it = |t: &str| says_hour(t, at) || names_hour_there(t, at);
    let took = owner_took(h.said, h.answered, h.lang);
    // A date of birth is no day they want.
    let of_birth = |t: &String| numbers_in(t).iter().any(|n| (1900 * MILLI..2020 * MILLI).contains(n));
    if took.iter().any(|t| !of_birth(t) && h.place.names_time(t, at) && names_it(t)) {
        return true;
    }
    // They have asked for something else since.
    let answers: Vec<&str> = h.answered.iter().filter_map(|a| a.split_once('\n')).map(|(_, a)| a).collect();
    if h.said.iter().filter(|s| !answers.contains(&s.as_str())).any(|s| { let o = other_terms(s, "", Some(at)); o.word || o.day }) {
        return false;
    }
    let task = if b.task.trim().is_empty() { &b.public_task } else { &b.task };
    if !h.place.days_wanted(&visit.when, task).contains(&at.date()) {
        return false;
    }
    match hour_asked(b, visit, at) {
        Hour::Same => true,
        Hour::Other => false,
        Hour::Within => {
            let first = h.lines.iter().find(|(_, t)| names_it(t));
            first.is_some_and(|(theirs, _)| *theirs) && !h.lines.iter().any(|(theirs, t)| *theirs && (crate::booking::names_beyond(t, &[at]) || names_beyond_there(t, at) || may_name_another(t, at)))
        }
    }
}

/// So many people as the errand has, where a number is given.
fn as_many(b: &UniversalBrief, said: &[String], n: Option<u32>) -> bool {
    let Some(n) = n.filter(|n| *n > 1) else { return true };
    let own = format!("{}\n{}\n{}", b.task, b.public_task, said.join("\n"));
    let there = named_beside_a_yes(&own, Some(notify_lang())).into_iter().flat_map(|(_, _, nums)| nums).any(|m| m == n);
    there || numbers_in(&own).contains(&(i128::from(n) * MILLI)) || number_words(&own.to_lowercase()).contains(&u64::from(n))
}

/// The offer `p`, handed over on the call, is just what the errand asks for. A thing the
/// owner set beside the time ("only with Dr. Li") is theirs to look at.
pub(super) fn offer_fits(b: &UniversalBrief, p: &Proposal, h: &Heard<'_>) -> bool {
    let Some(visit) = b.visit.as_ref().filter(|v| !b.only_asks && !ai_may_decide() && v.needs.is_empty()) else { return false };
    let g = &b.commit_guard;
    let free = |price: Option<i64>| price.is_none_or(|p| p == 0);
    let since = h.lines.iter().rposition(|(theirs, _)| !theirs).map_or(0, |i| i + 1);
    let last = |keep: fn(&str) -> bool| h.lines[since..].iter().any(|(theirs, t)| *theirs && keep(t));
    if !matches!(g.state, CommitState::None | CommitState::PendingCheck)
        || !g.refused.is_empty()
        || p.brief_revision != b.revision
        || !free(p.total_minor)
        || !free(p.unit_minor)
        || !as_many(b, h.said, p.quantity)
        || !only_papers(&p.conditions)
        || [&p.action, &p.notes].iter().any(|t| costs(t) || not_final(t) || (visit.kind != VisitKind::Cancel && names_term(t)))
        || h.lines.iter().any(|(theirs, t)| *theirs && costs(t))
        || last(not_final)
    {
        return false;
    }
    let task = if b.task.trim().is_empty() { &b.public_task } else { &b.task };
    let day = match h.place.days_wanted(&visit.when, task)[..] {
        [one] => Some(one),
        _ => None,
    };
    let at = p.at().or_else(|| Some(day?.and_time(time_of(&p.time_local)?)));
    match at {
        Some(at) => time_fits(b, visit, h, at),
        None if visit.kind == VisitKind::Cancel => p.time_local.trim().is_empty(),
        // The offer has no time, and the errand has one: nobody named another.
        None => {
            let only = b.limits.iter().filter_map(|l| if let LimitRule::Time { local, .. } = &l.kind { Some(time_of(local)) } else { None }).collect::<Vec<_>>();
            let set = match only[..] {
                [Some(time)] => day.map(|d| d.and_time(time)),
                _ => None,
            };
            p.time_local.trim().is_empty() && set.is_some_and(|at| !h.lines.iter().any(|(theirs, t)| *theirs && (crate::booking::names_beyond(t, &[at]) || names_beyond_there(t, at))) && time_fits(b, visit, h, at))
        }
    }
}

/// What came of the call is just what the errand asked for: the model that read it says so
/// (`v`), and nothing in the words says otherwise. `confirmed`: the line and the words of
/// theirs that settle it.
pub(super) fn done_as_asked(v: &Value, lines: &[&str], ctx: &VerifyCtx<'_>, confirmed: &(usize, String)) -> bool {
    let b = ctx.brief;
    let Some(visit) = b.visit.as_ref().filter(|_| !b.only_asks && !ai_may_decide()) else { return false };
    let since = |key: &str| evidence(lines, v.get(key), Side::Callee).is_some_and(|(at, _)| at >= confirmed.0);
    let any = |key: &str, field: &str| v.get(key).and_then(Value::as_array).into_iter().flatten().any(|x| x.get(field).and_then(Value::as_str).is_some_and(|s| !s.trim().is_empty()));
    let fee = v.get("commitments").and_then(Value::as_array).into_iter().flatten().any(|c| c.get("kind").and_then(Value::as_str) == Some("fee"));
    if v["as_asked"]["same"] != true || !b.commit_guard.refused.is_empty() || since("waits_for_us") || since("refused") || since("not_placed") || any("added", "what") || fee || confirmed.1.trim_end().ends_with(['?', '？', '؟']) {
        return false;
    }
    let said: Vec<(bool, &str)> = lines.iter().map(|l| side_of(l)).filter(|(side, _)| *side != Side::Other).map(|(side, t)| (side == Side::Callee, t)).collect();
    if said.iter().any(|(theirs, t)| *theirs && costs(t)) || lines[confirmed.0 - 1..].iter().any(|l| side_of(l).0 == Side::Callee && not_final(side_of(l).1)) {
        return false;
    }
    let like = |a: &str, b: &str| {
        let plain = |s: &str| s.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect::<String>();
        plain(a) == plain(b)
    };
    let shown = |need: &String| v["as_asked"]["needs"].as_array().into_iter().flatten().any(|n| n["need"].as_str().is_some_and(|s| like(s, need)) && evidence(lines, Some(n), Side::Callee).is_some());
    if !visit.needs.iter().all(shown) {
        return false;
    }
    let of = |side: bool| said.iter().filter(|(theirs, _)| *theirs == side).map(|(_, t)| *t).collect::<Vec<&str>>();
    let shifts = ctx.place.shifts(&of(true), &of(false));
    let heard = Heard { place: &ctx.place, lines: &said, said: ctx.owner_said, answered: ctx.owner_answered, lang: Lang::parse_any(ctx.owner_lang).unwrap_or(Lang::En) };
    match event_day(lines, v.get("event"), &ctx.place, &shifts) {
        Some((_, _, DayRead::At(at))) => {
            // The owner has said yes to another time since.
            let other = b.commit_guard.owner_approved && b.commit_guard.agreed.as_ref().and_then(|a| parse_local(&a.time_local)).is_some_and(|t| t != at);
            !other && time_fits(b, visit, &heard, at)
        }
        Some((_, _, DayRead::Unsaid)) => false,
        None => visit.kind == VisitKind::Cancel,
    }
}