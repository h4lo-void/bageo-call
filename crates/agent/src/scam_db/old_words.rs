// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

//! The word lists of this module as they were constants in the code before they moved into the data pack.
//! `the_pack_reads_as_the_old_constants` compares the pack with them.

pub(super) const NAME_LANGS: [&str; 9] = ["zh-TW", "zh-CN", "en", "ja", "ko", "es", "fr", "de", "pt"];

pub(super) const SHORT_WORD_ENDINGS: &[&str] = &["", "s", "es", "e", "x", "d", "ed", "ing", "er", "ers", "'s", "ly", "n", "en", "i", "he"];

pub(super) const ANTI_STALL_MARKERS: &[&str] = &[
    "165",
    "110",
    "112",
    "911",
    "報警",
    "报警",
    "掛斷",
    "挂断",
    "警察不會",
    "警察不会",
    "警察は電話で",
    "검찰은 전화로",
    "hang up",
    "auflegen",
    "call the official",
    "llamar al número oficial",
    "appeler le numéro officiel",
    "ligar para o número oficial",
];

pub(super) const EXTRA_HARD: &[(&str, &str)] = &[
    ("vi", "đọc mã xác minh"),
    ("vi", "gửi mã xác minh"),
    ("vi", "cung cấp mã xác minh"),
    ("vi", "nhập mã xác minh"),
    ("vi", "cho xin mã xác minh"),
    ("id", "sebutkan otp"),
    ("id", "sebutkan kode otp"),
    ("id", "sebutkan nomor otp"),
    ("id", "kirimkan kode otp"),
    ("id", "beritahu kode otp"),
    ("id", "kasih kode otp"),
    ("id", "minta kode otp"),
    ("id", "berikan kode rahasia"),
];

pub(super) const EXTRA_STRONG: &[(&str, &str)] = &[("vi", "mã xác minh"), ("id", "nomor otp"), ("id", "kode rahasia")];

pub(super) const WEAK_OWN_MATTER: &[&str] = &[
    "折り返し", "민원", "votre dossier", "seu pedido", "your claim",
    // en
    "your request", "your inquiry", "your enquiry", "following up on your", "regarding your case", "you contacted us",
    "returning your call",
    // zh-TW
    "您申請的", "你申請的", "調查結果", "調查的結果",
    // es, fr, de, pt, it
    "su consulta", "su solicitud", "devolver su llamada",
    "votre demande", "suite à votre appel",
    "ihre anfrage", "ihrer anfrage", "ihr anliegen", "ihrem anliegen", "ihres anliegens", "ihren rückruf", "ihrem rückruf",
    "sua solicitação", "retornando sua ligação",
    "la sua richiesta", "come da sua richiesta", "la sua pratica",
    // id, ms, tl, tr, vi
    "menindaklanjuti permintaan anda", "pertanyaan anda", "susulan permohonan anda", "tungkol sa request mo",
    "talebiniz üzerine", "phản hồi yêu cầu của",
    // ru
    "по вашему запросу", "по вашей заявке", "по вашему заявлению", "вашего обращения", "ваше обращение рассмотрено",
    // ja
    "お申し込みの件", "お申込みの件", "ご申請の件", "ご相談の件", "お問合せの件", "ご依頼いただいた件", "お電話いただいた件",
    // ko
    "신청하신 건", "문의해 주신", "접수해 주신", "요청해 주신", "남겨 주신 문의",
    // hi
    "आपके आवेदन के बारे में", "आपके अनुरोध के बारे में", "आपकी पूछताछ", "आपकी समस्या के बारे में", "आपने संपर्क किया था",
    // ar
    "بخصوص طلبك", "بشأن طلبك", "استفسارك",
];

#[test]
fn the_pack_reads_as_the_old_constants() {
    use crate::core_pack::{export, words::scam_db as pack};
    use std::collections::BTreeMap;

    let mut expected = BTreeMap::new();
    macro_rules! same {
        ($($name:ident),+ $(,)?) => {$(
            let (new, old) = (*pack::$name, $name);
            assert_eq!(new.len(), old.len(), "{}: length", stringify!($name));
            assert_eq!(new, old, "{}: items, order, repeats", stringify!($name));
            expected.insert(stringify!($name).to_string(), export::entry(&old));
        )+};
    }
    same!(NAME_LANGS, SHORT_WORD_ENDINGS, ANTI_STALL_MARKERS, EXTRA_HARD, EXTRA_STRONG, WEAK_OWN_MATTER);
    let file = std::fs::read_to_string(export::words_dir().join("scam_db.json")).unwrap();
    let lists: BTreeMap<String, serde_json::Value> = serde_json::from_str(&file).unwrap();
    assert_eq!(lists, expected, "the file holds the old constants, no more, no less");
    assert_eq!(export::render(&expected), file, "the file is the exporter's output");
}