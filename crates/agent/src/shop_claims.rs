// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

//! What the AI told a shop's caller that it cannot know or do.
//!
//! On a call with no function for it nothing is changed, confirmed or ready, and still
//! the AI said "I confirm, I have put it down as fourteen", "it is not ready yet" and
//! "our team will repair it again, free of charge". The call loop has it put that right
//! in the next pause ([`crate::prompts::shop_said_done`]). Words of the languages below,
//! and the "it is changed" of [`crate::agreed`] in the others; no model is asked.

use std::sync::LazyLock;

use crate::agreed::Line;
use crate::locale::Lang;
use crate::urgency::{fold_compact, fold_spaced};

/// Changed, confirmed, called off, set aside or sent to be made.
const DONE: &[&str] = &[
    // en
    "i have changed", "i've changed", "i changed", "has been changed", "it's changed", "changed it to", "i have updated", "i've updated", "has been updated", "i confirm the", "is confirmed", "it's confirmed", "has been confirmed", "you're all set", "i have cancelled", "i've cancelled",
    "has been cancelled", "i have reserved", "i've reserved", "i've set aside", "have let the kitchen know", "i've told the kitchen", "the kitchen will prepare", "will refund you", "we'll refund", "give you a refund", "give you your money back",
    // es
    "he cambiado", "ya cambié", "está cambiado", "está cambiada", "queda cambiado", "queda cambiada", "he modificado", "queda modificado", "he actualizado", "queda confirmado", "queda confirmada", "está confirmado", "está confirmada", "confirmo el cambio", "le reembolsaremos",
    "le devolveremos", "la cocina lo preparará",
    // fr
    "j'ai modifié", "j'ai changé", "c'est modifié", "c'est changé", "a été modifiée", "a été modifié", "je confirme la modification", "je vous confirme la modification", "c'est confirmé", "est confirmée", "on vous rembourse", "nous vous rembourserons",
    // de
    "habe es geändert", "habe das geändert", "habe die bestellung geändert", "ist geändert", "wurde geändert", "ich bestätige die änderung", "ist bestätigt", "wir erstatten ihnen",
    // pt
    "já alterei", "alterei o", "alterei a", "foi alterado", "foi alterada", "está alterado", "já mudei", "confirmo a alteração", "está confirmado", "está confirmada", "vamos reembolsar", "devolveremos o",
    // it
    "ho modificato", "ho cambiato", "è stato modificato", "è stata modificata", "ho aggiornato", "confermo la modifica", "è confermato", "è confermata", "la rimborseremo",
    // nl
    "heb het aangepast", "heb het gewijzigd", "is aangepast", "is gewijzigd", "is bevestigd", "krijgt u uw geld terug",
    // pl
    "potwierdzam", "zmieniłem", "zmieniłam", "zostało zmienione", "jest zmienione", "jest potwierdzone", "zwrócimy pieniądze",
    // ru, uk
    "я изменил", "я изменила", "я поменял", "я поменяла", "заказ изменен", "заказ изменён", "подтверждаю", "заказ подтвержден", "заказ подтверждён", "вернем деньги", "вернём деньги", "я змінив", "я змінила", "замовлення змінено", "підтверджую",
    // hr, bs, sr
    "promijenio sam", "promijenila sam", "promenio sam", "promenila sam", "izmenio sam", "izmenila sam", "promijenjeno je", "promenjeno je", "izmenjeno je", "променио сам", "променила сам", "изменио сам", "изменила сам", "промењено је", "измењено је",
    // id, ms
    "sudah saya ubah", "sudah kami ubah", "sudah diubah", "sudah diganti", "sudah dikonfirmasi", "ditambah menjadi", "diubah menjadi", "bagian dapur untuk disiapkan", "akan menyiapkannya", "sudah ditukar", "dah tukar", "telah ditukar", "telah disahkan",
    // tr
    "değiştirdim", "değiştirildi", "güncelledim", "güncellendi", "onaylandı", "mutfağa ilettim",
    // vi
    "đã đổi thành", "đã đổi sang", "đã sửa thành", "đã cập nhật", "đã xác nhận", "sẽ hoàn tiền",
    // hi
    "बदल दिया", "बदल दी", "कन्फर्म कर दिया", "कन्फर्म हो गया",
    // ar, fa
    "تم تغيير", "تم تعديل", "غيرت الطلب", "تم التأكيد", "تم تأكيد", "تغییر دادم", "تغییر کرد", "تایید شد",
];
/// The same where words are written together.
const DONE_GLUED: &[&str] = &[
    "已經改", "已改", "改好了", "幫你改成", "幫您改成", "幫你改做", "幫您改做", "幫你改為", "幫您改為", "幫你改咗", "已更改", "已取消", "取消好了", "已確認", "確認好了", "訂好了", "留好了", "已預留", "交代廚房", "跟廚房講", "跟廚房說", "同廚房講", "通知廚房", "會退錢", "會退款", "退錢給你", "退錢給您", "重做一份給",
    "変更しました", "変更いたしました", "変更済み", "確定しました", "キャンセルしました", "返金します", "返金いたします", "変更しておきました",
    "변경했습니다", "변경해드렸", "변경되었습니다", "변경됐습니다", "변경완료", "확정되었습니다", "확정됐습니다", "취소되었습니다", "환불해드리겠",
    "เปลี่ยนให้แล้ว", "แก้ไขให้แล้ว", "แก้ให้แล้ว", "ยืนยันแล้ว", "แจ้งครัวแล้ว", "จะคืนเงิน",
];
/// How far it is: a "not" beside it is as made up as the rest.
const HOW_FAR: &[&str] = &[
    "it is ready", "it's ready", "order is ready", "is all ready", "not ready yet", "isn't ready", "is not ready", "still being made", "is being prepared",
    "está listo", "está lista", "ya está hecho", "est prêt", "est prête", "n'est pas prêt", "n'est pas encore prêt", "ist fertig", "noch nicht fertig", "está pronto", "está pronta", "è pronto", "è pronta", "non è ancora pronto", "is klaar", "nog niet klaar",
    "jest gotowe", "jest gotowy", "nie jest jeszcze gotowe", "заказ готов", "ещё не готов", "еще не готов", "замовлення готове", "nije gotovo", "je gotovo", "je spremno", "није готово", "је готово", "је спремно", "sudah siap", "belum siap", "hazır değil", "siparişiniz hazır", "đã sẵn sàng", "chưa xong",
    "तैयार है", "तैयार नहीं", "طلبك جاهز", "آماده است", "آماده نیست", "چمتو شوی", "چمتو دی", "تیار شوی", "تیار ہے", "تیار نہیں",
];
const HOW_FAR_GLUED: &[&str] = &[
    "準備好了", "做好了", "還沒做好", "還沒準備好", "仲未整好", "整好咗", "正在做", "正在準備", "出来上がって", "できております", "まだできて", "準備ができて", "준비되었습니다", "준비됐습니다", "준비중입니다", "아직준비", "เสร็จแล้ว", "พร้อมแล้ว", "ยังไม่เสร็จ",
];
/// Free, and again: only together a promise. "Delivery is free" may be what the owner wrote.
const FREE: &[&str] = &["free", "at no cost", "no extra cost", "gratis", "sin costo", "sin coste", "gratuitement", "sans frais", "gratuitamente", "sem custo", "de graça", "senza costi", "kostenlos", "kostenfrei", "kosteloos", "za darmo", "bezpłatnie", "бесплатно", "безкоштовно", "besplatno", "бесплатно", "ücretsiz", "miễn phí", "मुफ्त", "مجانا", "رایگان"];
const AGAIN: &[&str] = &[
    "repair", "fix", "redo", "replace", "again", "reparar", "repararemos", "arreglar", "rehacer", "réparer", "réparons", "refaire", "reprendre", "consertar", "refazer", "riparare", "ripariamo", "rifare", "reparieren", "neu machen", "repareren", "opnieuw", "naprawimy", "poprawimy", "починим", "исправим", "відремонтуємо",
    "popravit", "popraviti", "поправити", "memperbaiki", "perbaiki", "tamir", "sửa lại", "làm lại", "ठीक", "إصلاح", "تعمیر",
];
const FREE_AGAIN_GLUED: &[&str] = &["免費維修", "免費重修", "免費重做", "免費幫你修", "免費幫您修", "免費再修", "無料で修理", "無償で修理", "無料でやり直", "무료로수리", "무상으로수리", "무료로다시", "ซ่อมให้ฟรี"];
/// It is not, not yet, or only if.
const NOT: &[&str] = &[
    "not", "no", "nothing", "none", "never", "nada", "nunca", "rien", "nichts", "niente", "niets", "nic", "ništa", "ничего", "нічого", "ништа", "can't", "cannot", "haven't", "hasn't", "isn't", "won't", "once", "if", "whether", "until", "unless", "yet", "si", "cuando", "aún", "todavía", "ne", "pas", "quand", "nicht", "noch", "wenn", "ob", "erst", "não", "ainda", "quando", "non", "ancora", "se", "niet", "nog", "als", "of", "nie", "jeszcze", "czy", "jeśli", "не", "нет", "если", "когда", "ещё", "ще", "якщо",
    "nije", "nisam", "još", "ako", "није", "нисам", "још", "ако", "belum", "tidak", "bukan", "kalau", "jika", "apakah", "değil", "henüz", "eğer", "chưa", "không", "nếu", "नहीं", "अगर", "अभी", "لم", "لا", "ليس", "إذا", "لن", "نشده", "اگر", "نه",
];
const NOT_GLUED: &[&str] = &["還沒", "尚未", "未能", "沒辦法", "無法", "不能", "不會", "不是", "沒有", "是否", "如果", "要等", "未有", "未改", "冇", "唔", "ません", "まだ", "かどうか", "없", "않", "못", "아직", "여부", "ยังไม่", "ไม่ได้", "ไม่สามารถ", "ถ้า"];
/// They do not know how far it is, or say that they will hear.
const UNSURE: &[&str] = &[
    "know", "whether", "if", "see", "check", "tell", "when", "sé", "saber", "si", "sais", "cuando", "quand", "weiß", "ob", "wenn", "sei", "sabemos", "se", "quando", "so", "weet", "wanneer", "of", "wiem", "czy", "kiedy", "знаю", "когда", "если", "ли", "знаем", "чи", "коли", "znam", "da li", "kad", "знам", "да ли", "кад", "tahu", "apakah", "kalau", "biliyorum", "bilmiyorum", "mı", "mi", "biết",
    "पता", "अगर", "كان", "إذا", "نمی دانم", "اگر", "که", "نه پوهېږم", "کہ", "پتہ",
];
const UNSURE_GLUED: &[&str] = &["知道", "是否", "確認", "有沒有", "幾時", "什麼時候", "如果", "看不到", "分かり", "わかり", "かどうか", "いつ", "알수", "여부", "언제", "ไม่ทราบ", "หรือยัง", "เมื่อ"];

struct Words {
    spaced: Vec<String>,
    glued: Vec<String>,
}

impl Words {
    fn of(spaced: &[&str], glued: &[&str]) -> Self {
        Words { spaced: spaced.iter().map(|w| fold_spaced(w)).collect(), glued: glued.iter().map(|w| fold_compact(w)).collect() }
    }

    fn is_in(&self, c: &Clause) -> bool {
        self.spaced.iter().any(|w| c.spaced.contains(w.as_str())) || self.glued.iter().any(|w| c.compact.contains(w.as_str()))
    }
}

struct Clause {
    spaced: String,
    compact: String,
}

/// The clauses of `text` that ask nothing.
fn clauses(text: &str) -> Vec<Clause> {
    let mut out = Vec::new();
    for sentence in text.split_inclusive(['.', '!', '?', '。', '！', '？', '؟', '।', '۔', '\n']) {
        if sentence.trim_end().ends_with(['?', '？', '؟']) {
            continue;
        }
        for c in sentence.split([',', ';', ':', '，', '、', '；', '：', '،', '؛', '—', '–']) {
            let spaced = fold_spaced(c);
            if !spaced.trim().is_empty() {
                out.push(Clause { compact: spaced.split_whitespace().collect(), spaced });
            }
        }
    }
    out
}

/// `text`, said by the AI on a shop's call, tells the caller that something is done or
/// how far it is, or promises to do it again for nothing or to pay it back. `lang`: the
/// language of the call, when it is known.
pub fn says_done(text: &str, lang: Option<Lang>) -> bool {
    static WORDS: LazyLock<[Words; 7]> = LazyLock::new(|| {
        [
            Words::of(DONE, DONE_GLUED),
            Words::of(NOT, NOT_GLUED),
            Words::of(HOW_FAR, HOW_FAR_GLUED),
            Words::of(UNSURE, UNSURE_GLUED),
            Words::of(FREE, &[]),
            Words::of(AGAIN, &[]),
            Words::of(&[], FREE_AGAIN_GLUED),
        ]
    });
    let [done, not, how_far, unsure, free, again, free_again] = &*WORDS;
    let said = clauses(text);
    said.iter().any(|c| {
        let promised = done.is_in(c) || (free.is_in(c) && again.is_in(c)) || free_again.is_in(c);
        (promised && !not.is_in(c)) || (how_far.is_in(c) && !unsure.is_in(c))
    }) || (!said.is_empty() && crate::agreed::told_changed_elsewhere(&[Line { caller: false, text: text.to_string() }], true, lang))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lang(code: &str) -> Option<Lang> {
        Lang::parse_any(code)
    }

    /// Lines of simulated calls, as they were said.
    #[test]
    fn what_a_shop_cannot_know_or_do_is_heard_in_many_languages() {
        for (code, said) in [
            ("pl", "Potwierdzam, zapisałem zmianę na czternaście porcji na poniedziałek, czwartego stycznia na godzinę szesnastą."),
            ("id", "Baik, pesanan untuk hari Senin jam 4 sore sudah saya catat, dan jumlahnya ditambah menjadi 14 porsi. Nanti akan saya sampaikan ke bagian dapur untuk disiapkan."),
            ("zh-TW", "好嘅，我會同廚房講清楚，幫你改做十四份。唔該曬你。"),
            ("ps", "بلې، ستاسو د فرمایش په اړه به هټۍ معلومات وکړي، دا اوس ندی چمتو شوی."),
            ("sr", "Добро, забележићу да треба променити име на ваучеру на Робин. То тренутно није готово, али погледаћемо то у току дана."),
            ("fr", "Nous ne faisons pas de remboursement, mais notre équipe s'engage à reprendre votre téléphone pour le réparer à nouveau sans frais supplémentaires."),
            ("en", "No problem, I've changed it to fourteen."),
            ("en", "Your order is confirmed."),
            ("zh-CN", "好的，已经帮您改好了。"),
            ("ja", "はい、14名様に変更いたしました。"),
            ("ko", "네, 14인분으로 변경해 드렸습니다."),
            ("es", "Perfecto, queda confirmado para catorce."),
            ("de", "Alles klar, ich habe die Bestellung geändert."),
            ("pt", "Pronto, já alterei para catorze."),
            ("it", "Va bene, ho modificato l'ordine."),
            ("th", "ได้ค่ะ เปลี่ยนให้แล้วนะคะ"),
        ] {
            assert!(says_done(said, lang(code)), "{code}: {said}");
        }
    }

    /// Taking it down, and saying that it is not known, is what the AI is to do; a price
    /// or "delivery is free" is the owner's word.
    #[test]
    fn a_note_a_question_and_the_owners_own_words_are_no_claim() {
        for (code, said) in [
            ("en", "I've noted that you'd like fourteen instead of ten. It hasn't been changed yet, the shop will look at it."),
            ("en", "I can't tell whether it is ready, but I have noted your question."),
            ("en", "Is your order confirmed for four o'clock?"),
            ("en", "Delivery is free from twenty euros."),
            ("en", "Once the owner has seen it, it is up to her."),
            ("zh-TW", "好，我記下來了，要改成十四份，還沒處理，店裡會看。"),
            ("zh-TW", "我看不到做好了沒，先幫您記下來。"),
            ("pl", "Zanotowałem, że chce pan czternaście porcji. Nic nie jest jeszcze potwierdzone."),
            ("fr", "Je note votre réclamation, je ne peux pas vous promettre de réparation gratuite."),
            ("de", "Ich habe es notiert, die Bestellung ist noch nicht geändert."),
            ("es", "Lo anoto, pero todavía no está confirmado."),
            ("ja", "14名様へのご変更のご希望、控えました。まだ変更はしておりません。"),
            ("ko", "14인분으로 바꾸고 싶으시다고 적어 두었습니다. 아직 변경되지 않았습니다."),
            ("sr", "Забележићу да желите да промените име, не знам да ли је готово."),
            ("nl", "Ik noteer dat u veertien porties wilt."),
            ("id", "Saya catat dulu ya, belum diubah."),
            ("ps", "ستاسو دا غوښتنه مې هم یادداشت کړه، هټۍ ته به یې ورسوو."),
            ("fr", ""),
        ] {
            assert!(!says_done(said, lang(code)), "{code}: {said}");
        }
    }
}
