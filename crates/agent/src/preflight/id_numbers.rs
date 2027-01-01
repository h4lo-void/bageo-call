// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

//! The number of a document (an ID card, a passport, a health card), told from
//! the number of a parcel or an order by what it is called beside it: the
//! errand needs the second one said, the first one goes nowhere.

use super::{key_hits, skip_connectors};
use crate::errands::private_facts::lower_same_len;

/// What a document or its number is called. An ASCII one is a whole word.
pub(super) const ID_KEYS: &[&str] = &[
    "證件號", "证件号", "證件字號", "證件", "证件", "身分證字號", "身分證號", "身分證", "身份證號", "身份證", "身份证号", "身份证", "居留證", "居留证", "統一證號", "健保卡", "医保卡", "社保卡", "社保号", "病歷號", "病历号", "護照號碼", "护照号码", "護照", "护照", "駕照", "驾照", "駕駛執照", "驾驶证",
    "マイナンバー", "個人番号", "保険証", "被保険者番号", "在留カード", "免許証", "パスポート", "旅券番号",
    "주민등록", "주민번호", "외국인등록", "여권", "운전면허", "건강보험증",
    "passport", "driver license", "driver's license", "drivers license", "driving licence", "driving license", "id number", "id no", "id card", "identity card", "identity number", "national id", "national insurance", "social security", "ssn", "nhs number", "medicare number", "health card", "medical record number", "tax id",
    "aadhaar", "aadhar", "pan card", "voter id", "nric", "mykad", "hkid", "philhealth", "umid", "nik", "ktp", "bpjs", "nomor identitas", "kad pengenalan", "no ic", "ic number",
    "cccd", "cmnd", "căn cước", "chứng minh nhân dân", "hộ chiếu", "bảo hiểm y tế", "บัตรประชาชน", "ประจำตัวประชาชน", "พาสปอร์ต", "หนังสือเดินทาง",
    "आधार", "पैन कार्ड", "पासपोर्ट", "আধার", "পরিচয়পত্র", "এনআইডি", "পাসপোর্ট", "ஆதார்", "ఆధార్", "આધાર", "شناختی کارڈ",
    "رقم الهوية", "الهوية", "الرقم القومي", "جواز السفر", "الإقامة", "کد ملی", "شماره ملی", "گذرنامه", "תעודת זהות", "מספר זהות", "דרכון",
    "dni", "nif", "curp", "rut", "cédula", "cedula", "pasaporte", "documento de identidad", "número de identidad", "seguridad social", "licencia de conducir", "tarjeta sanitaria",
    "passeport", "carte d'identité", "sécurité sociale", "carte vitale", "permis de conduire",
    "ausweisnummer", "personalausweis", "reisepass", "passnummer", "führerschein", "krankenversicherungsnummer", "versichertennummer", "sozialversicherungsnummer", "ahv-nummer",
    "cpf", "rg", "passaporte", "carteira de identidade", "cartão de cidadão", "cartão do sus", "cnh", "codice fiscale", "passaporto", "carta d'identità", "tessera sanitaria",
    "bsn", "burgerservicenummer", "paspoort", "identiteitskaart", "rijbewijs", "rijksregisternummer", "pesel", "paszport", "paszportu", "dowód osobisty", "dowodu osobistego", "rodné číslo", "občanský průkaz", "občiansky preukaz", "cestovní pas",
    "паспорт", "снилс", "полис омс", "рнокпп", "егн", "tc kimlik", "kimlik no", "kimlik numarası", "pasaport", "ehliyet", "personnummer", "fødselsnummer", "cpr-nummer", "cpr", "henkilötunnus", "passin numero",
    "személyi igazolvány", "személyi szám", "taj szám", "útlevél", "cnp", "buletin", "pașaport", "ταυτότητα", "αμκα", "διαβατήριο", "oib", "kennitala", "asmens kodas", "personas kods", "isikukood",
];

/// What a parcel, an order or a booking is called, its beginning where it bends.
const PARCEL_KEYS: &[&str] = &[
    "包裹", "快遞", "快递", "宅配", "物流", "貨運", "货运", "運單", "运单", "單號", "单号", "訂單", "订单", "訂購", "预订号", "預約編號", "預約號", "预约号", "荷物", "伝票", "追跡", "送り状", "お問い合わせ番号", "注文", "予約番号",
    "소포", "택배", "송장", "운송장", "주문", "예약번호", "예약 번호", "등기",
    "parcel", "package", "shipment", "tracking", "waybill", "consignment", "courier", "delivery", "order", "booking", "reservation", "invoice",
    "paquete", "envío", "envio", "pedido", "guía", "seguimiento", "rastreo", "reserva", "factura", "colis", "commande", "suivi", "réservation", "facture", "paket", "sendung", "bestellung", "bestellnummer", "auftrag", "buchung", "rechnung",
    "encomenda", "rastreio", "rastreamento", "pacco", "spedizione", "ordine", "prenotazione", "bestelling", "zending", "przesył", "paczk", "zamówieni", "посыл", "заказ", "накладн", "отправлен", "замовлен", "пратк", "поръчк",
    "kargo", "sipariş", "takip", "bưu kiện", "bưu phẩm", "đơn hàng", "vận đơn", "mã đơn", "kiện hàng", "pesanan", "kiriman", "bungkusan", "tempahan", "พัสดุ", "คำสั่งซื้อ", "ออเดอร์", "طرد", "شحنة", "طلب", "تتبع", "بسته", "سفارش", "مرسوله", "رهگیری", "חבילה", "הזמנה", "משלוח",
    "पार्सल", "ऑर्डर", "कूरियर", "पैकेट", "পার্সেল", "অর্ডার", "பார்சல்", "ஆர்டர்", "δέμα", "παραγγελία", "αποστολή", "försändelse", "beställning", "kolli", "pakke", "ordre", "forsendelse", "bestilling", "paketti", "tilaus", "lähetys", "zásilk", "zásielk", "objednávk", "csomag", "rendelés", "colet", "comandă",
];

/// Letters a carrier's number begins with, and nobody's telephone.
const CARRIERS: &[&str] = &["SF", "JD", "YT", "JT", "EMS", "UPS", "DHL"];
/// Letters written right before a telephone number.
const PHONE_LETTERS: &[&str] = &["HP", "TEL", "TLP", "TLF", "WA", "PH", "P", "M", "T", "CEL", "MOB", "FAX", "NO", "GSM", "LET"];

#[derive(Clone, Copy, PartialEq, Debug)]
pub(super) enum Named {
    Parcel,
    Id,
}

/// The end of the last of `keys` in `text`, both in lower case. A Latin one
/// begins a word, and a short one is a whole word.
fn last_named(text: &str, keys: &[&str]) -> Option<usize> {
    keys.iter()
        .flat_map(|k| text.match_indices(*k).map(move |(i, _)| (i, i + k.len(), *k)))
        .filter(|(at, end, k)| {
            let latin = k.chars().next().is_some_and(|c| c.is_ascii_alphabetic());
            let letter = |c: Option<char>| c.is_some_and(|c| c.is_ascii_alphanumeric());
            !latin || !letter(text[..*at].chars().next_back()) && (k.len() >= 5 || !letter(text[*end..].chars().next()))
        })
        .map(|(_, end, _)| end)
        .max()
}

/// What the number at `start..end` is called in its own sentence: the nearest
/// name before it, or one right after it.
pub(super) fn named(chars: &[char], start: usize, end: usize) -> Option<Named> {
    let ends = |c: &&char| !matches!(**c, '。' | '！' | '？' | '!' | '?' | '\n' | ';' | '；' | '।');
    let mut before: Vec<char> = chars[..start].iter().rev().take_while(ends).take(40).copied().collect();
    before.reverse();
    let before = lower_same_len(&before.into_iter().collect::<String>());
    match (last_named(&before, ID_KEYS), last_named(&before, PARCEL_KEYS)) {
        (Some(id), Some(parcel)) if parcel > id => return Some(Named::Parcel),
        (Some(_), _) => return Some(Named::Id),
        (None, Some(_)) => return Some(Named::Parcel),
        (None, None) => {}
    }
    let after = lower_same_len(&chars[end.min(chars.len())..].iter().take_while(ends).take(12).collect::<String>());
    if last_named(&after, ID_KEYS).is_some() {
        Some(Named::Id)
    } else {
        last_named(&after, PARCEL_KEYS).map(|_| Named::Parcel)
    }
}

/// The letters right before a number make it a carrier's: SF0012345678.
pub(super) fn carrier_letters(letters: &str, called: Option<Named>) -> bool {
    let own = (1..=3).contains(&letters.len()) && letters.chars().all(|c| c.is_ascii_uppercase()) && !PHONE_LETTERS.contains(&letters);
    own && match called {
        Some(Named::Parcel) => true,
        Some(Named::Id) => false,
        None => CARRIERS.contains(&letters),
    }
}

/// How many of the groups of digits, from the first, are written as the number of
/// a document or a card is (Aadhaar and My Number 4-4-4, MyKad 6-2-4, the Korean
/// 6-7, the Thai 1-4-5-2-1, CPF 3.3.3-2, 12 to 19 digits in one); 0: none.
pub(super) fn id_groups(groups: &[usize]) -> usize {
    const SHAPES: &[&[usize]] = &[&[4, 4, 4, 4], &[4, 4, 4], &[6, 2, 4], &[1, 4, 5, 2, 1], &[6, 7], &[5, 7, 1], &[3, 3, 3, 2]];
    if groups.first().is_some_and(|g| (12..=19).contains(g)) {
        return 1;
    }
    SHAPES.iter().find(|s| groups.starts_with(s)).map_or(0, |s| s.len())
}

/// Letters and digits in one as such a number has them, `A` a capital and `9` a
/// digit: a Taiwanese ID, NRIC, DNI, NIE, PAN, NINO, codice fiscale, CURP.
const SHAPES: &[&str] = &["A999999999", "AA99999999", "A9999999A", "99999999A", "AAAAA9999A", "AA999999A", "AAAAAA99A99A999A", "AAAA999999AAAAAA99", "AAAA999999AAAAAAA9", "99999999999999999A"];

/// Blanks what has the shape of such a number, character by character.
pub(super) fn mask_shapes(s: &str) -> String {
    let mut chars: Vec<char> = s.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        let len = chars[i..].iter().take_while(|c| c.is_ascii_alphanumeric()).count();
        if (9..=18).contains(&len) {
            let shape: String = chars[i..i + len].iter().map(|c| if c.is_ascii_digit() { '9' } else if c.is_ascii_uppercase() { 'A' } else { 'a' }).collect();
            // A Taiwanese one is typed with a small letter too: its second place is 1, 2, 8 or 9.
            let taiwan = matches!(shape.as_str(), "A999999999" | "a999999999") && matches!(chars[i + 1], '1' | '2' | '8' | '9');
            let other = shape != "A999999999" && SHAPES.contains(&shape.as_str()) && named(&chars, i, i + len) != Some(Named::Parcel);
            if taiwan || other {
                chars[i..i + len].fill('…');
            }
        }
        i += len.max(1);
    }
    chars.into_iter().collect()
}

/// The name of a document at `at..end` and the number it goes with.
pub(super) fn span(s: &str, at: usize, end: usize) -> Option<(usize, usize)> {
    value(s, end).map(|(_, to)| (at, to))
}

/// The number a document's name ending at `end` goes with.
fn value(s: &str, end: usize) -> Option<(usize, usize)> {
    let from = end + skip_connectors(&s[end..]);
    let len = token_len(&s[from..]);
    if len > 0 {
        return Some((from, from + len));
    }
    // "आधार नंबर है 1234…", "NIK saya 3201…", "Aadhaar (UIDAI): …": a few words lie between.
    let rest = &s[from..];
    let mut before = ' ';
    for (i, c) in rest.char_indices().take(24) {
        if matches!(c, ',' | '，' | '、' | '。' | '.' | ';' | '；' | '!' | '?' | '！' | '？' | '\n' | '…' | '〔') {
            return None;
        }
        if !before.is_ascii_alphanumeric() && (c.is_ascii_digit() || c.is_ascii_uppercase() || ('０'..='９').contains(&c)) {
            let len = token_len(&rest[i..]);
            let digits = rest[i..i + len].chars().filter(|c| c.is_numeric()).count();
            if digits >= 5 && len >= 6 {
                let between = lower_same_len(&rest[..i]);
                return last_named(&between, PARCEL_KEYS).is_none().then_some((from + i, from + i + len));
            }
        }
        if c.is_numeric() {
            return None;
        }
        before = c;
    }
    None
}

/// How much of `body`, from its start, is the number of a document: letters and
/// digits, in groups with spaces, hyphens, dots or slashes between them. Not a date.
fn token_len(body: &str) -> usize {
    let c: Vec<(usize, char)> = body.char_indices().take(48).collect();
    let digit = |c: char| c.is_ascii_digit() || ('０'..='９').contains(&c);
    let part = |c: char| c.is_ascii_alphanumeric() || digit(c);
    let at = |i: usize| c.get(i).map(|x| x.1);
    let byte = |i: usize| c.get(i).map_or_else(|| c.last().map_or(0, |(b, x)| b + x.len_utf8()), |x| x.0);
    let (mut i, mut chars, mut digits, mut end) = (0, 0, 0, 0);
    let mut groups: Vec<usize> = Vec::new();
    loop {
        let from = i;
        while at(i).is_some_and(part) {
            i += 1;
        }
        let len = i - from;
        let own = c[from..i].iter().filter(|x| digit(x.1)).count();
        let upper = c[from..i].iter().all(|x| digit(x.1) || x.1.is_ascii_uppercase());
        if groups.is_empty() {
            if own == 0 && !(1..=4).contains(&len) || own == 0 && !upper {
                return 0;
            }
        } else {
            let spaced = at(from - 1) == Some(' ');
            let short = groups.iter().all(|g| *g <= 6);
            let check = len == 1 && own == 0 && upper;
            let fits = own == len && (!spaced || (own >= 2 && short)) || check || (own > 0 && upper && !spaced);
            let of_time = at(i).is_some_and(|x| "年月日號号點点時时分位人個个份:：%".contains(x));
            if len == 0 || !fits || of_time {
                break;
            }
        }
        groups.push(len);
        chars += len;
        digits += own;
        end = byte(i);
        // The check digit of a Hong Kong ID: A123456(7).
        if at(i) == Some('(') && at(i + 1).is_some_and(part) && at(i + 2) == Some(')') {
            end = byte(i + 3);
            break;
        }
        if chars > 24 || !(at(i).is_some_and(|x| matches!(x, ' ' | '-' | '.' | '/' | '－' | '‐' | '–')) && at(i + 1).is_some_and(part)) {
            break;
        }
        i += 1;
    }
    let date = matches!(groups.as_slice(), [4, 1..=2, 1..=2] | [1..=2, 1..=2, 4] | [1..=2, 1..=2, 2]) && digits == chars;
    if chars >= 5 && digits >= 3 && !date { end } else { 0 }
}

/// The numbers of documents in `text`, where it names one itself or `question`,
/// which it answers, asks for one.
pub(crate) fn given(text: &str, question: &str) -> Vec<String> {
    let mut out: Vec<String> = key_hits(&lower_same_len(text), ID_KEYS).into_iter().filter_map(|(_, end)| value(text, end)).map(|(a, b)| text[a..b].to_string()).collect();
    if out.is_empty() && last_named(&lower_same_len(question), ID_KEYS).is_some() {
        let mut before = ' ';
        for (i, c) in text.char_indices() {
            let len = if before.is_ascii_alphanumeric() || before == '+' { 0 } else { token_len(&text[i..]) };
            let digits = text[i..i + len].chars().filter(|c| c.is_numeric()).count();
            // A telephone number beside it is none.
            if digits >= 5 && !(text[i..].starts_with('0') && digits <= 11) {
                out.push(text[i..i + len].to_string());
                break;
            }
            before = c;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::super::redact_for_model;
    use super::*;

    #[test]
    fn a_documents_number_never_goes_out() {
        for (text, number) in [
            ("マイナンバーは1234-5678-9012です、予約をお願いします", "1234-5678-9012"),
            ("マイナンバー 1234 5678 9012 で確認して", "1234 5678 9012"),
            ("मेरा आधार नंबर है 1234 5678 9012, कल का समय लो", "1234 5678 9012"),
            ("My Aadhaar is 1234 5678 9012, book me for tomorrow", "1234 5678 9012"),
            ("Book me a visit, 1234 5678 9012 is what they ask for", "1234 5678 9012"),
            ("NIK saya 3201234567890123, daftarkan besok", "3201234567890123"),
            ("Daftarkan besok, 3201234567890123", "3201234567890123"),
            ("No. IC / kad pengenalan 900504-14-5678, tolong tempah", "900504-14-5678"),
            ("Marca una cita, DNI 12345678Z, mañana", "12345678Z"),
            ("Marque para amanhã, CPF 123.456.789-09", "123.456.789-09"),
            ("Prends rendez-vous, numéro de sécurité sociale 1 90 05 75 123 456 78", "90 05 75 123"),
            ("Termin morgen, Personalausweis L01X00T47", "L01X00T47"),
            ("Запиши на завтра, паспорт 4509 123456", "4509 123456"),
            ("Запиши на завтра, СНИЛС 123-456-789 01", "123-456-789 01"),
            ("เลขบัตรประชาชน 1-2345-67890-12-1 นัดพรุ่งนี้", "1-2345-67890-12-1"),
            ("احجز غدا، رقم الهوية 1098765432", "1098765432"),
            ("Đặt lịch mai, số CCCD là 079090001234", "079090001234"),
            ("幫我掛號，身分證字號A123456789", "A123456789"),
            ("帮我挂号，身份证11010519900504123X", "11010519900504123X"),
            ("幫我掛號，護照號碼 312 345 678", "312 345 678"),
            ("병원 예약, 주민등록번호 900504-1234567", "900504-1234567"),
            ("Zapisz mnie, PESEL 90050412345", "90050412345"),
        ] {
            let out = redact_for_model(text);
            assert!(!out.contains(number) && out.contains('…'), "{text}: {out}");
        }
        // A telephone number with letters right before it.
        for text in ["Kabari ke HP081234567890 ya", "Call back TEL0912345678", "WA081234567890"] {
            assert!(!redact_for_model(text).contains("1234567"), "{text}: {}", redact_for_model(text));
        }
    }

    #[test]
    fn the_number_of_a_parcel_or_an_order_stays() {
        for text in [
            "荷物の再配達をお願いして。伝票番号は1234-5678-9012、明日の午前",
            "问一下我的快递到哪了，单号SF0012345678",
            "SF0012345678 到哪裡了，幫我問",
            "問包裹到哪了，單號 1234 5678 9012",
            "帶身分證去領包裹，單號1234-5678-9012",
            "택배 어디쯤인지 물어봐, 송장번호 1234-5678-9012",
            "Ask where my parcel is, tracking number 1234 5678 9012",
            "Frag nach der Sendung 123456789012",
            "Pregunta por el pedido 202612250012",
            "Где моя посылка, трек 1234 5678 9012",
            "พัสดุเลขที่ 1234-5678-9012 ถึงไหนแล้ว",
            "طرد رقم 1234 5678 9012 أين هو",
            "Đơn hàng 1234-5678-9012 đang ở đâu",
        ] {
            assert_eq!(redact_for_model(text), text);
        }
        // Told apart in one breath.
        let both = redact_for_model("訂單1234-5678-9012，マイナンバーは9876-5432-1098");
        assert!(both.contains("1234-5678-9012") && !both.contains("9876"), "{both}");
    }

    #[test]
    fn a_document_with_no_number_leaves_the_rest_alone() {
        for text in [
            "護照過期了，問換發要帶什麼，2 張照片夠嗎",
            "Renew my passport on 2027-01-05 at 10:30",
            "Ask if a passport photo costs 12 dollars for 4 people",
            "身分證當天帶去，12月25日下午3點，4位",
            "Frage, ob der Reisepass bis 24.12.2026 fertig ist",
            "여권 사진 찍으러 12월 25일 3시에",
            "Hỏi xem hộ chiếu mất 15 ngày hay 20 ngày",
        ] {
            assert_eq!(redact_for_model(text), text);
        }
    }

    #[test]
    fn an_answer_to_the_question_for_one_is_found() {
        for (question, answer, number) in [
            ("他們要您的身分證字號，是多少？", "A123456789", "A123456789"),
            ("What is your Aadhaar number?", "it is 1234 5678 9012", "1234 5678 9012"),
            ("Quel est votre numéro de sécurité sociale ?", "1 90 05 75 123 456 78", "1 90 05 75 123 456 78"),
            ("What time suits you?", "passport 312345678, at 7", "312345678"),
        ] {
            assert_eq!(given(answer, question), [number], "{question}");
        }
        assert!(given("0912345678", "身分證和電話？").is_empty() && given("7:30, 4 people", "What time?").is_empty());
    }
}
