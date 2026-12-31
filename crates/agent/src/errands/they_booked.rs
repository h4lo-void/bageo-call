// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

//! The other side of an errand's call says that it is in their book: "your
//! appointment is confirmed", "we have you down". The owner may have agreed to
//! nothing yet, and has to know that it is held for them all the same. Only the
//! words of the languages below; a table that "is taken" is none of them.

use std::sync::LazyLock;

use super::universal::sentences;
use crate::urgency::{fold_compact, fold_spaced};

/// Beginnings of words count ("queda confirmad" is confirmado and confirmada).
const BOOKED: &[&str] = &[
    // en
    "appointment is confirmed", "booking is confirmed", "reservation is confirmed", "order is confirmed", "table is confirmed", "slot is confirmed", "is now confirmed", "is confirmed for", "you're confirmed", "you are confirmed", "have you down", "got you down",
    "i've put you down", "we've put you down", "have put you down", "i've booked you", "we've booked you", "have booked you", "you're booked", "you are booked", "is booked for you", "is reserved for you", "you're all set", "you are all set", "order is placed", "order has been placed", "i have booked", "i've booked", "we have booked", "we've booked",
    // es, pt
    "queda confirmad", "quedó confirmad", "está confirmad", "queda reservad", "quedó reservad", "queda agendad", "quedó agendad", "queda anotad", "quedó anotad", "le he reservado", "te he reservado", "te agendé", "le agendé", "turno confirmado", "cita confirmada", "reserva confirmada",
    "fica confirmad", "ficou confirmad", "fica reservad", "ficou reservad", "fica marcad", "ficou marcad", "está marcad", "fica agendad", "ficou agendad", "está agendad",
    // fr, it, ro
    "est confirmé", "rendez-vous est pris", "c'est réservé", "j'ai réservé", "vous ai réservé", "vous ai inscrit", "vous êtes inscrit", "c'est noté pour", "tout est noté pour", "è confermat", "ho prenotato", "le ho segnato", "este confirmat", "v-am programat", "v-am rezervat", "am rezervat",
    // de, nl, sv, da, no, fi
    "ist bestätigt", "ist eingetragen", "sie eingetragen", "für sie reserviert", "für sie gebucht", "für sie vorgemerkt", "alles ist gebucht", "reservierung steht fest", "is bevestigd", "voor u gereserveerd", "voor u genoteerd", "u staat genoteerd", "är bokad", "är bekräftad", "er booket", "er bekræftet", "er bekreftet", "on vahvistettu",
    // pl, cs, sk, sl, hr, bs, sr, mk, bg
    "jest potwierdzon", "została potwierdzon", "jest zarezerwowan", "zarezerwowałem", "zarezerwowałam", "zapisałem pan", "zapisałam pan", "je potvrzen", "máte rezervováno", "zapsal jsem vás", "zapsala jsem vás", "je potvrden", "zapísal som vás", "zapísala som vás", "je potrjen",
    "je potvrđen", "upisao sam vas", "upisala sam vas", "rezervisao sam", "rezervisala sam", "rezervirao sam", "rezervirala sam", "је потврђен", "уписао сам вас", "уписала сам вас", "е потврден", "е потвърден", "записах ви", "запазих ви",
    // ru, uk, be
    "подтвержден", "записал вас", "записала вас", "вас записал", "вы записаны", "забронировал", "підтверджен", "записав вас", "вас записав", "ви записані", "забронював", "забронювала", "пацверджан", "запісаў вас", "запісала вас",
    // lv, lt, et, ca
    "esmu pierakstījusi", "esmu pierakstījis", "esu užregistravusi", "esu užregistravęs", "ir pierakstīts", "ir pierakstīta", "on juba kinnitatud", "on kinnitatud", "panin teile aja kirja", "ja tenim la cita", "queda reservat", "us he apuntat",
    // hu, el, sq, tr, az
    "visszaigazoltam", "megerősítve", "lefoglaltam", "beírtam önt", "felírtam önt", "επιβεβαιώθηκε", "είναι επιβεβαιωμέν", "σας έκλεισα", "është konfirmuar", "u konfirmua", "konfirmova takimin", "e konfirmova", "ju kam rezervuar", "onaylandı", "onaylanmıştır", "rezervasyonunuz yapıldı", "randevunuz oluşturuldu", "sizi yazdım", "təsdiqləndi", "təsdiq olundu", "yerinizi qeyd etdim", "sizi qeyd etdim",
    // vi, id, ms, fil, sw
    "đã đặt cho", "đã giữ chỗ", "đã xác nhận", "sudah dikonfirmasi", "sudah terkonfirmasi", "sudah saya booking", "sudah kami pesankan", "sudah dijadwalkan", "telah disahkan", "telah ditempah", "confirmed na", "kumpirmado na", "naka-book na", "imethibitishwa", "umethibitishwa",
    // hi, ne, bn, ur
    "कन्फर्म हो गया", "कन्फर्म हो गई", "कन्फर्म कर दिया", "कन्फर्म कर दी", "कन्फर्म है", "बुक कर दिया", "बुक कर दी", "कन्फर्म भयो", "पक्का भयो", "কনফার্ম হয়ে গেছে", "কনফার্ম করা হয়েছে", "কনফার্ম করা হলো", "নিশ্চিত করা হয়েছে", "নিশ্চিত করা হলো", "বুক করে দিলাম", "کنفرم ہو گیا", "کنفرم ہو گئی", "کنفرم کر دیا", "بک کر دیا",
    // ar, fa, he, ka, hy
    "تم الحجز", "تم حجز", "تم تأكيد", "تم التأكيد", "حجزك مؤكد", "موعدك مؤكد", "حجزت لك", "حجزنا لك", "تایید شد", "تأیید شد", "رزرو شد", "رزرو کردم", "ההזמנה אושרה", "ההזמנה מאושרת", "התור אושר", "התור מאושר", "התור נקבע", "רשמתי אותך", "שמרתי לך", "დადასტურებულია", "უკვე დავადასტურე", "დაგიჯავშნეთ", "ჩაგწერეთ", "հաստատված է", "հաստատվեց", "ամրագրված է",
];
const BOOKED_GLUED: &[&str] = &[
    "預約已確認", "預約確認好了", "訂位已確認", "訂位確認好了", "訂好了", "約好了", "預約好了", "預訂好了", "預定好了", "預約成功", "預訂成功", "登記好了", "已登記", "已經登記", "幫您登記了", "幫你登記了", "留好了", "安排好了", "已經幫您訂", "已經幫你訂", "已經幫您約", "已經幫你約", "已經幫您預", "已經幫你預", "已經幫您登記", "已經幫你登記",
    "已經幫您安排", "已經幫你安排", "已經幫您留", "已經幫你留", "已幫您訂", "已幫您預", "已幫您登記", "已幫您安排", "已幫您留", "已為您預", "已為您登記", "已為您安排", "已為您留", "留咗", "訂咗", "book咗", "登記咗",
    "予約を承りました", "ご予約承りました", "にて承りました", "予約が確定", "ご予約確定", "予約が完了", "ご予約完了", "予約いたしました", "予約しました", "お取りしました", "お取りいたしました", "確保しました", "確保いたしました",
    "예약해드렸", "예약도와드렸", "예약진행해드렸", "예약해두었", "예약해뒀", "예약잡아드렸", "예약되셨", "예약완료", "예약이완료", "예약확정", "예약이확정", "예약이되었", "예약되었습니다", "예약됐습니다", "접수해드렸", "접수되었습니다", "접수됐습니다",
    "จองให้แล้ว", "จองไว้ให้แล้ว", "จองเรียบร้อย", "ยืนยันการจองแล้ว", "ยืนยันแล้ว", "ยืนยันเรียบร้อย", "นัดให้แล้ว", "ลงคิวให้แล้ว",
];
/// More of the same, read only once the call is over ([their_words]): what is asked of
/// their words during a call stays as it was.
const BOOKED_GLUED_AFTER: &[&str] = &["已經為您訂", "已經為您約", "已經為您預", "已經為您登記", "已經為您安排", "已經為您留"];
/// Before it in the same clause: it is not so, or only may be.
const NOT: &[&str] = &[
    "not", "no", "never", "isn't", "hasn't", "haven't", "can", "can't", "cannot", "could", "would", "shall", "sin", "nunca", "pas", "ne", "jamais", "nicht", "noch", "não", "ainda", "non", "niet", "nog", "nie", "není", "не", "нет", "ні", "nije", "nisam", "није", "inte", "ikke", "ei", "nem", "nu", "δεν", "nuk", "değil", "chưa", "không", "belum", "tidak", "bukan", "hindi",
    "नहीं", "না", "نہیں", "لم", "لا", "ليس", "لن", "غير", "نه", "هنوز", "לא", "არ", "ვერ", "չի", "չեմ", "չենք",
];
const NOT_GLUED: &[&str] = &["還沒", "尚未", "沒有", "無法", "不能", "是否", "如果", "要是", "若", "等您", "等你", "之後", "確認後", "的話", "這樣才", "才算", "まだ", "次第", "たら", "れば", "場合", "아직", "이미", "하면", "시면", "후에", "ยังไม่", "ไม่ได้", "ถ้า", "หาก", "เมื่อ"];
/// After it in the same clause: once it is.
const THEN_GLUED: &[&str] = &["たら", "れば", "次第", "되면", "하면", "시면", "之後", "以後", "的話", "แล้วจะ"];
/// It asks.
const ASKS_GLUED: &[&str] = &["嗎", "吗", "か", "ไหม", "หรือยัง"];
/// The first word of a clause before it: only if, or once, something else is done.
const ONLY_IF: &[&str] = &[
    "if", "once", "when", "until", "unless", "before", "after", "as soon as", "si", "cuando", "en cuanto", "antes", "quand", "dès que", "avant", "wenn", "sobald", "falls", "bevor", "se", "quando", "assim que", "appena", "als", "zodra", "jeśli", "gdy", "jak tylko", "jestli", "až", "pokud", "keď", "ak", "если", "когда", "как только", "якщо", "коли", "ако", "когато",
    "ako", "kad", "čim", "αν", "όταν", "nëse", "kur", "eğer", "nếu", "khi", "sau khi", "jika", "kalau", "setelah", "kung", "ikiwa", "अगर", "जब", "যদি", "اگر", "جب", "وقتی", "إذا", "لو", "عندما", "قبل", "אם", "თუ", "եթե", "ha", "dacă", "când", "hvis", "når", "om", "när", "jos", "kun",
];
/// They have no room after all, or took it off again.
const GONE: &[&str] = &[
    "is cancelled", "is canceled", "been cancelled", "been canceled", "i've cancelled", "i've canceled", "fully booked", "not confirmed", "not booked", "won't put you down", "queda cancelad", "está cancelad", "estamos completos", "estamos llenos", "foi cancelad", "ficou cancelad", "est annulé", "c'est complet", "on est complet", "ist storniert", "è annullat", "отменил", "отменен",
    "скасован", "anulowan", "zrušen", "iptal edildi", "iptal ettim", "đã hủy", "sudah dibatalkan", "تم إلغاء", "रद्द कर",
];
const GONE_GLUED: &[&str] = &["取消了", "已取消", "取消好了", "先不登記", "先不幫", "不登記了", "客滿", "滿了", "キャンセルしました", "取り消しました", "満席", "취소했", "취소됐", "취소해드렸", "만석", "ยกเลิกแล้ว", "ยกเลิกให้แล้ว", "เต็มแล้ว"];

/// Folded, each beginning at a word.
fn spaced(words: &[&str]) -> Vec<String> {
    words.iter().map(|w| format!(" {}", fold_spaced(w).trim())).collect()
}

fn glued(words: &[&str]) -> Vec<String> {
    words.iter().map(|w| fold_compact(w)).collect()
}

struct Lists {
    booked: Vec<String>,
    booked_glued: Vec<String>,
    booked_glued_after: Vec<String>,
    not: Vec<String>,
    not_glued: Vec<String>,
    then_glued: Vec<String>,
    asks_glued: Vec<String>,
    only_if: Vec<String>,
    gone: Vec<String>,
    gone_glued: Vec<String>,
}

static LISTS: LazyLock<Lists> = LazyLock::new(|| Lists {
    booked: spaced(BOOKED),
    booked_glued: glued(BOOKED_GLUED),
    booked_glued_after: glued(BOOKED_GLUED_AFTER),
    not: NOT.iter().map(|w| fold_spaced(w)).collect(),
    not_glued: glued(NOT_GLUED),
    then_glued: glued(THEN_GLUED),
    asks_glued: glued(ASKS_GLUED),
    only_if: ONLY_IF.iter().map(|w| fold_spaced(w)).collect(),
    gone: spaced(&[GONE, *crate::core_pack::words::errands::WONT_TAKE].concat()),
    gone_glued: glued(GONE_GLUED),
});

/// `sentence` says that it is booked; or that it is not to be any more.
pub(super) fn says(sentence: &str) -> Option<bool> {
    says_by(sentence, false)
}

/// [says], `after` the call with the words that are read only then.
fn says_by(sentence: &str, after: bool) -> Option<bool> {
    let l = &*LISTS;
    if sentence.trim_end().ends_with(['?', '？', '؟']) {
        return None;
    }
    let clauses: Vec<&str> = sentence.split([',', ';', ':', '，', '；', '：', '、', '،', '؛']).collect();
    let mut only_if = false;
    let mut glued_before = String::new();
    for clause in clauses {
        let (low, compact) = (fold_spaced(clause), fold_compact(clause));
        // "Sí, queda confirmada" is a yes, and so is a "si" with nothing after it.
        let yes = clause.trim_start().to_lowercase().starts_with(['s']) && clause.trim_start().chars().nth(1).is_some_and(|c| matches!(c, 'í' | 'ì' | 'Í' | 'Ì'));
        only_if |= !yes && l.only_if.iter().any(|w| low != *w && low.starts_with(w.as_str()));
        let at = l.booked.iter().filter_map(|w| low.find(w.as_str())).min();
        if at.is_some_and(|at| !only_if && !l.not.iter().any(|w| format!("{} ", &low[..at]).contains(w.as_str()))) {
            return Some(true);
        }
        let at = l.booked_glued.iter().chain(l.booked_glued_after.iter().filter(|_| after)).filter_map(|w| compact.find(w.as_str())).min();
        if at.is_some_and(|at| {
            let before = format!("{glued_before}{}", &compact[..at]);
            !only_if && !l.not_glued.iter().any(|w| before.contains(w.as_str())) && !l.then_glued.iter().any(|w| compact[at..].contains(w.as_str())) && !l.asks_glued.iter().any(|w| compact.ends_with(w.as_str()))
        }) {
            return Some(true);
        }
        if !only_if && (l.gone.iter().any(|w| low.contains(w.as_str())) || l.gone_glued.iter().any(|w| compact.contains(w.as_str()))) {
            return Some(false);
        }
        glued_before.push_str(&compact);
    }
    None
}

/// The other side's sentence that it is booked, the last one on the call
/// (`lines`: its merged dialogue). None: they said no such thing, or took it
/// back after that.
pub fn their_words(lines: &[&str]) -> Option<String> {
    let mut held = None;
    for sentence in lines.iter().filter_map(|l| l.strip_prefix("對方：")).flat_map(sentences) {
        match says_by(&sentence, true) {
            Some(true) => held = Some(sentence.trim().to_string()),
            Some(false) => held = None,
            None => {}
        }
    }
    held
}

#[cfg(test)]
mod tests {
    use super::*;

    fn heard(lines: &[&str]) -> Option<String> {
        let lines: Vec<String> = lines.iter().map(|l| format!("對方：{l}")).collect();
        their_words(&lines.iter().map(String::as_str).collect::<Vec<_>>())
    }

    #[test]
    fn a_shop_that_says_it_is_booked_is_heard_in_many_languages() {
        for said in [
            "Your appointment is confirmed, Sam la.",
            "Understood, la. We have you down, and we look forward to seeing you.",
            "Rezervimi është konfirmuar për të enjten në orën 10:30.",
            "Perfecto, su cita queda confirmada para el lunes.",
            "Sí, señor, queda confirmada.",
            "Pronto, ficou marcado para as 16h.",
            "Très bien, votre rendez-vous est confirmé.",
            "Gut, ich habe Sie eingetragen.",
            "Хорошо, я вас записала.",
            "Dobře, termín je potvrzený.",
            "Tamam, randevunuz onaylandı.",
            "Vâng, em đã xác nhận lịch cho anh.",
            "تمام، تم تأكيد الحجز.",
            "ठीक है, आपका अपॉइंटमेंट कन्फर्म हो गया।",
            "好的，已經幫您登記好了。",
            "好嘅，幫你留咗位喇。",
            "かしこまりました、ご予約を承りました。",
            "네, 월요일 네 시로 예약해 드렸습니다.",
            "바비큐 제외하고 1박으로 예약 도와드렸고요, 입금해 주시면 확정됩니다.",
            "Alles ist gebucht: Das Zimmer kostet 160 Euro.",
            "Parfait, tout est noté pour ce vendredi.",
            "Lieliski, esmu pierakstījusi Jāni.",
            "Molt bé, doncs ja tenim la cita per demà.",
            "ได้ค่ะ จองให้แล้วนะคะ",
        ] {
            assert!(heard(&[said]).is_some_and(|s| !s.is_empty() && said.ends_with(&s)), "{said}");
        }
    }

    #[test]
    fn a_question_a_condition_and_a_taken_table_are_no_booking() {
        for said in [
            "Shall I put you down for four?",
            "Once I have your number, your appointment is confirmed.",
            "Your appointment is not confirmed yet.",
            "That slot is booked, I'm afraid.",
            "I have noted your requested time.",
            "Si me da su nombre, queda confirmada.",
            "Todavía no está confirmada.",
            "Sobald Sie bezahlen, ist der Termin fix, dann ist er bestätigt.",
            "Der Termin ist noch nicht bestätigt.",
            "如果您確定，就幫您訂好了。",
            "還沒幫您登記好了。",
            "要不要先幫您登記？",
            "ご予約が確定しましたら、お電話します。",
            "まだ予約が確定していません。",
            "아직 예약이 확정되지 않았습니다.",
            "ยังไม่ได้ยืนยันแล้ว",
            "თუმცა დეპოზიტის გარეშე ჯავშანს ვერ დავადასტურებ.",
            "დეტალების მიღების შემდეგ დავადასტურებ.",
        ] {
            assert_eq!(heard(&[said]), None, "{said}");
        }
    }

    #[test]
    fn what_they_said_last_counts() {
        assert_eq!(heard(&["Your appointment is confirmed.", "Oh, sorry, we are fully booked that day."]), None);
        assert_eq!(heard(&["已經幫您登記好了。", "那我先不登記，您再打來。"]), None);
        assert_eq!(heard(&["C'est noté pour demain 19 h.", "Pardon, demain c'est complet."]), None);
        assert_eq!(heard(&["Your appointment is confirmed.", "If you are late, it is cancelled."]).as_deref(), Some("Your appointment is confirmed."));
        assert_eq!(their_words(&["接聽：Your appointment is confirmed."]), None, "the AI's own words");
    }
}
