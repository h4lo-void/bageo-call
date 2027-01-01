// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

//! What tells the language of a place that [`crate::urgency`] has no word list
//! of, in Latin letters: a few of its everyday words. "Not one of the listed
//! languages" does not: Zulu on a call to South Africa read as Afrikaans.

/// Everyday words said on the phone, no hellos and none that English has:
/// languages written in Latin letters, then those speech-to-text puts into them.
const WORDS: &[(&str, &[&str])] = &[
    ("af", &["ek", "jy", "ons", "het", "nie", "kan", "met", "wie", "praat", "vandag", "vandaag", "môre", "asseblief", "dankie", "waarmee", "hoe", "jou", "watter", "graag", "oop", "beskikbaar", "bespreking"]),
    ("nb", &["jeg", "hva", "kan", "hjelpe", "deg", "med", "vi", "har", "ikke", "åpent", "morgen", "takk", "det", "er", "på", "og", "som", "skal", "snakke", "bestille", "ledig", "kveld", "klokken"]),
    ("is", &["ég", "get", "hjálpað", "þér", "hvað", "við", "erum", "ekki", "takk", "já", "opið", "morgun", "það", "er", "hvernig", "og"]),
    ("sk", &["ako", "vám", "môžem", "pomôcť", "prosím", "ďakujem", "áno", "máme", "nie", "je", "zajtra", "dnes", "hodín", "čo", "sme", "na"]),
    ("ms", &["boleh", "saya", "bantu", "encik", "puan", "cik", "nak", "apa", "terima", "kasih", "kami", "ada", "esok", "hari", "ini", "pukul", "tak", "untuk", "dengan", "berapa", "orang", "awak", "ya"]),
    ("gl", &["que", "lle", "podo", "axudar", "grazas", "mañá", "temos", "non", "unha", "hoxe", "quere", "para"]),
    ("sw", &["karibu", "naweza", "kukusaidia", "nini", "asante", "ndiyo", "tuna", "kesho", "leo", "saa", "hapana", "mimi", "niko", "nitakuja", "jioni", "kwa", "gani", "yako", "wewe"]),
    ("sl", &["prosim", "kako", "vam", "lahko", "pomagam", "hvala", "imamo", "jutri", "danes", "uri", "kaj", "ni", "smo", "je", "želite", "pokličite"]),
    ("hr", &["izvolite", "kako", "vam", "mogu", "pomoći", "hvala", "imamo", "sutra", "danas", "sati", "nije", "što", "smo", "je", "trebate", "možete"]),
    ("sr", &["izvolite", "kako", "vam", "mogu", "pomoći", "hvala", "imamo", "sutra", "danas", "sati", "nije", "šta", "smo", "je", "treba", "možete"]),
    ("et", &["kuidas", "saan", "teid", "aidata", "palun", "aitäh", "jah", "homme", "täna", "meil", "on", "kell", "mis", "ei", "kas", "soovite"]),
    ("lv", &["kā", "varu", "jums", "palīdzēt", "lūdzu", "paldies", "jā", "rīt", "šodien", "mums", "ir", "pulksten", "nav", "vai", "ko", "klausos"]),
    ("lt", &["kuo", "galiu", "jums", "padėti", "prašau", "ačiū", "taip", "rytoj", "šiandien", "mes", "turime", "valandą", "yra", "ar", "klausau", "ir"]),
    ("sq", &["si", "mund", "t'ju", "ju", "ndihmoj", "faleminderit", "po", "nesër", "sot", "kemi", "ora", "është", "për", "çfarë", "dëshironi", "ne"]),
    ("az", &["sizə", "necə", "kömək", "edə", "bilərəm", "buyurun", "təşəkkür", "bəli", "sabah", "bu", "gün", "saat", "yox", "var", "nə", "üçün"]),
    ("eu", &["zer", "behar", "duzu", "nola", "lagun", "dezaket", "eskerrik", "asko", "bai", "bihar", "gaur", "dugu", "ordua", "nahi", "da", "zaitut"]),
    ("ca", &["què", "puc", "ajudar", "digui", "gràcies", "tenim", "demà", "avui", "amb", "això", "però", "vol", "voleu", "hora", "molt", "els"]),
    ("ceb", &["unsa", "akong", "ikatabang", "nimo", "kanimo", "ninyo", "ugma", "karon", "naa", "mi", "dili", "pila", "kami", "imong", "among", "ka", "kinsa"]),
    ("jv", &["wonten", "ingkang", "saged", "kula", "biyantu", "nuwun", "inggih", "mboten", "sesuk", "punapa", "panjenengan", "sampun", "badhe"]),
    ("te", &["cheppu", "cheppandi", "enduku", "chesavu", "chesaru", "naku", "meeku", "ela", "cheyagalanu", "sahayam", "emi", "em", "kavali", "ledu", "undi", "ee", "repu", "andi", "meeru", "nenu", "cheppali", "asalu", "gurinchi", "chesthunnanu"]),
    ("ta", &["enna", "venum", "vendum", "sollunga", "unga", "ungalukku", "eppadi", "udhavi", "nandri", "illa", "irukku", "naalai", "naalaikku", "naan", "neenga", "seri", "panna", "evlo"]),
    ("kn", &["yenu", "enu", "beku", "heli", "nimage", "nimma", "hege", "sahaya", "illa", "ide", "naale", "naanu", "neevu", "maadi", "madabahudu", "yaavaga", "eshtu"]),
    ("ml", &["enthanu", "enthu", "entha", "venam", "vendathu", "parayu", "ningalkku", "ningal", "engane", "sahayikkan", "nanni", "illa", "undu", "naale", "njan", "aanu", "cheyyam"]),
    ("mr", &["kay", "kaay", "pahije", "sanga", "tumhala", "mi", "kashi", "madat", "karu", "shakto", "shakte", "aahe", "udya", "amhi", "tumhi", "aahet"]),
    ("gu", &["shu", "joiye", "tamne", "hu", "kevi", "rite", "madad", "kari", "shaku", "aabhar", "nathi", "che", "chhe", "kale", "tame", "tamare"]),
    ("bn", &["bolun", "apnake", "apni", "kivabe", "kibhabe", "sahajyo", "korte", "pari", "dhonnobad", "nei", "ache", "ami", "bolchi", "lagbe", "amra", "koto"]),
    ("pa", &["chahida", "dasso", "tuhanu", "tuhadi", "kiven", "sakda", "sakde", "dhanwad", "tusi", "assi", "kinne", "haanji"]),
    ("ne", &["chahiyo", "tapai", "tapailai", "kasari", "maddat", "garna", "sakchhu", "sakchu", "dhanyabad", "chha", "chhaina", "bholi", "hajur"]),
    ("si", &["mokakda", "mokak", "oya", "oyata", "karanna", "puluwan", "sthuthiyi", "heta", "naha", "mama", "kohomada", "oyage"]),
    ("ar", &["shnu", "chno", "bghiti", "bghit", "wakha", "kayf", "mumkin", "momkin", "nsa3dek", "3afak", "3ndna", "ayez", "awez", "bikam", "bokra", "ghedda", "daba", "kifash", "ashno"]),
];

/// Letters that, of the languages above, only this one and its close kin write.
fn own_letter(code: &str, c: char) -> bool {
    match code {
        "nb" => matches!(c, 'ø' | 'æ'),
        "is" => matches!(c, 'ð' | 'þ'),
        "sk" => matches!(c, 'ľ' | 'ĺ' | 'ŕ' | 'ď' | 'ť' | 'ň'),
        "sl" | "hr" | "sr" => matches!(c, 'č' | 'š' | 'ž'),
        "et" => c == 'õ',
        "lv" => matches!(c, 'ā' | 'ē' | 'ī' | 'ģ' | 'ķ' | 'ļ' | 'ņ'),
        "lt" => matches!(c, 'ą' | 'ę' | 'ė' | 'į' | 'ų'),
        "sq" => c == 'ë',
        "az" => c == 'ə',
        _ => false,
    }
}

/// How many different words of `said` are of the language `code`.
pub(crate) fn told(code: &str, said: &str) -> usize {
    let Some((_, list)) = WORDS.iter().find(|(c, _)| *c == code) else { return 0 };
    let said = said.to_lowercase().replace('’', "'");
    let mut seen: Vec<&str> = Vec::new();
    for w in said.split(|c: char| !(c.is_alphanumeric() || c == '\'')).filter(|w| !w.is_empty()) {
        if !seen.contains(&w) && (list.contains(&w) || w.chars().any(|c| own_letter(code, c))) {
            seen.push(w);
        }
    }
    seen.len()
}

/// Of `codes`, the one two or more words of `said` are of, more than of any other.
pub(super) fn best<'a>(codes: impl Iterator<Item = &'a str>, said: &str) -> Option<&'a str> {
    let mut all: Vec<(usize, &str)> = codes.map(|c| (told(c, said), c)).collect();
    all.sort_by(|a, b| b.0.cmp(&a.0));
    let (n, code) = *all.first()?;
    (n >= 2 && all.get(1).is_none_or(|(next, _)| *next < n)).then_some(code)
}

/// Small words that stand in names.
const IN_NAMES: &[&str] = &[
    "de", "la", "le", "les", "du", "des", "del", "da", "do", "dos", "das", "di", "e", "y", "et", "und", "and", "of", "the", "van", "der", "den", "el", "al",
    "von", "zu", "zum", "zur", "by", "at", "in", "bin", "binti", "a", "au", "aux", "to",
];

/// `said` is a name and hellos, as speech-to-text writes names: a shop's, a
/// person's ("Hello, Sri Krishna Sweets Bangalore"). No language is told by it.
pub(super) fn names_only(said: &str) -> bool {
    let letters = || said.chars().filter(|c| c.is_alphabetic());
    if !letters().any(char::is_lowercase) || !letters().any(char::is_uppercase) {
        return false;
    }
    said.split(|c: char| c.is_whitespace() || matches!(c, '-' | '/')).filter(|w| w.chars().any(char::is_alphabetic)).all(|w| {
        let w = w.trim_matches(|c: char| !c.is_alphabetic());
        let lower = w.to_lowercase();
        w.starts_with(char::is_uppercase) || IN_NAMES.contains(&lower.as_str()) || super::LATIN_GREETINGS.contains(&lower.as_str())
    })
}
