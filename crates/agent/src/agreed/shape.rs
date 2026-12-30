// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

//! What stands beside a yes in the core languages. No list has all the ways to say "not
//! yet" ("the roster is still at the shop", "my sister has not written back"), so it is
//! the other way round here too: the sentence with the yes in it has the time, thanks, a
//! goodbye, who they are and whom they bring, that they will be there, or a small request;
//! with anything else in one breath with it the yes is asked for again. What they go on to
//! in another sentence (what it costs, the way, a reason) is another matter, and the model
//! has to have heard that they agreed. The other languages have the same in
//! [`super::tongues`].
//!
//! The words are listed by what they mean, and only if they cannot be half of a "not
//! yet": "text me" is here, "I'll text you" is not.

use super::*;

#[cfg(test)]
mod tests;

/// Words that are no more than politeness, agreement or grammar, beside [`LIGHT`] and the
/// words for yes. Never a verb of saying, asking, knowing or waiting.
const NEUTRAL: &[&str] = &[
    // en
    "also", "too", "there", "here", "am", "are", "you're", "your", "my", "our", "mine", "ours", "sir", "madam", "ma'am", "mr", "mrs", "ms", "dr", "guys", "indeed", "totally", "both", "lot", "lots", "many", "o'clock", "am", "pm", "sharp", "morning", "afternoon", "evening", "noon", "date", "slot", "appointment", "booking", "reservation", "cheers", "ta", "welcome", "yep", "yup", "yea", "aye", "bye", "goodbye",
    "today", "tomorrow", "tonight", "help", "thing", "let's", "grand", "heaps", "awesome", "fantastic", "amazing", "ideal", "super", "marvelous", "splendid",
    // es
    "también", "con", "su", "sus", "tu", "mis", "nuestra", "nuestro", "usted", "ustedes", "señorita", "don", "doña", "así", "a", "ya", "mucho", "mil", "mañana", "tarde", "noche", "punto", "cita", "reserva", "turno", "hora", "igualmente", "encantado", "encantada", "muy", "amable", "tan", "sip", "ajá", "adiós", "chao", "chau", "fenomenal", "fantástico", "maravilloso", "ideal", "enero", "hoy", "pasado", "puede", "podría", "recordatorio", "dirección", "mensaje", "horas", "mismo", "misma",
    // fr
    "aussi", "avec", "votre", "vos", "ton", "ta", "ma", "mon", "mes", "notre", "nos", "madame", "monsieur", "mademoiselle", "mille", "matin", "midi", "soir", "après", "pile", "rendez", "réservation", "créneau", "pareillement", "enchanté", "salut", "ciao", "génial", "super", "formidable", "nickel", "bonjour", "ouaip", "ouais", "gentil", "aimable", "celui", "là", "y", "encore", "aujourd'hui", "pouvez", "pourriez", "adresse", "valide", "bien",
    // de
    "mit", "ihre", "ihr", "ihnen", "ihren", "sie", "dir", "dich", "dein", "deine", "mein", "meine", "meinem", "meiner", "meinen", "unser", "unsere", "unserem", "unserer", "herr", "frau", "herzlichen", "besten", "tausend", "lieben", "vormittag", "nachmittag", "mittag", "morgens", "früh", "punkt", "reservierung", "buchung", "ebenfalls", "ebenso", "gleichfalls", "servus", "tschüss", "tschau", "ciao",
    "super", "spitze", "wunderbar", "perfekt", "prima", "hervorragend", "ausgezeichnet", "so", "es", "zu", "zum", "zur", "vom", "beim", "freue", "nett", "lieb", "ihrer", "heute", "können", "könnten", "erinnerung", "nachricht",
    // pt
    "com", "seu", "sua", "seus", "suas", "teu", "tua", "meu", "minha", "nosso", "nossa", "dona", "moço", "moça", "você", "vocês", "manhã", "tarde", "noite", "ponto", "reserva", "agendamento", "marcação", "igualmente", "prazer", "tchau", "ótimo", "maravilha", "legal", "show", "excelente", "também", "já", "tá", "né", "viu", "hoje", "aí", "pode", "poderia", "lembrete", "endereço", "mensagem", "horas", "confirma", "confirme", "perfeitamente", "serve", "amanhã", "a", "à", "às", "ao",
];

/// Whom they bring, or who it is for. By itself it says nothing against it; "my sister has
/// not written back" has more in it.
const PEOPLE: &[&str] = &[
    "wife", "husband", "daughter", "son", "kid", "kids", "child", "children", "mom", "mum", "dad", "mother", "father", "sister", "brother", "friend", "partner", "family", "girlfriend", "boyfriend", "mujer", "esposa", "marido", "esposo", "hija", "hijo", "hijos", "niño", "niña", "niños", "madre", "padre", "mamá", "papá", "hermana", "hermano", "amiga", "amigo", "familia",
    "femme", "mari", "fille", "fils", "enfant", "enfants", "mère", "père", "maman", "papa", "sœur", "soeur", "frère", "amie", "ami", "famille", "ehefrau", "mann", "ehemann", "tochter", "sohn", "kind", "kindern", "kinder", "mutter", "vater", "mama", "schwester", "bruder", "freundin", "freund", "familie",
    "mulher", "filha", "filho", "filhos", "mãe", "pai", "irmã", "irmão", "crianças", "criança", "família",
];

/// That they come, and when: an answer to "at ten, right?" by itself.
const COMES: &[&str] = &[
    "i'll be there", "i will be there", "we'll be there", "we will be there", "i'll come", "i will come", "we'll come", "i'll arrive", "i will arrive", "i'll get there", "i'll be in", "i'll be on time", "i'm coming", "we're coming", "i'll see you", "i'll be with you", "count on me", "i'll make it", "i'll bring", "i'll be bringing", "we'll arrive", "we'll see you",
    "llegaré", "llegaremos", "llego", "iré", "iremos", "estaré", "estaremos", "acudiré", "ahí estaré", "allí estaré", "allí nos vemos", "nos vemos", "voy con", "vendré", "vendremos", "cuente conmigo", "llevaré",
    "j'arriverai", "j'arrive", "nous arriverons", "je viendrai", "je viens", "nous viendrons", "on viendra", "je serai là", "je serai", "nous serons", "on sera", "j'y serai", "on y sera", "comptez sur moi", "je passerai", "j'amène", "j'apporterai",
    "ich komme", "wir kommen", "komme ich", "kommen wir", "ich bin", "wir sind", "bin ich", "sind wir", "ich werde da sein", "ich werde kommen", "wir werden da sein", "ich bringe", "bringe ich",
    "chego", "chegarei", "chegamos", "vou chegar", "estarei", "estaremos", "vou estar", "vou aí", "irei", "iremos", "vou com", "eu vou", "pode contar comigo", "levarei", "vou levar",
];
/// Goes with [`COMES`].
const COMES_HOW: &[&str] = &[
    "early", "earlier", "ahead", "before", "beforehand", "on time", "in time", "punctual", "minutes", "minute", "mins", "min", "bit", "little", "few", "couple", "about", "around", "bringing", "along", "temprano", "antes", "puntual", "minutos", "minuto", "unos", "unas", "poco", "poquito", "rato", "ahí", "allí", "avance", "peu", "minutes", "environ", "heure", "à l'heure", "quelques", "là",
    "früher", "eher", "pünktlich", "minuten", "bisschen", "ein paar", "etwas früher", "paar", "rechtzeitig", "vorher", "dort", "da", "etwa", "ungefähr", "cedo", "mais cedo", "pontual", "pontualmente", "uns", "umas", "pouco", "pouquinho", "lá",
];
const NUMBERS: &[&str] = &[
    "two", "three", "four", "five", "ten", "fifteen", "twenty", "dos", "tres", "cuatro", "cinco", "diez", "quince", "veinte", "deux", "trois", "quatre", "cinq", "dix", "quinze", "vingt", "zwei", "drei", "vier", "fünf", "zehn", "fünfzehn", "zwanzig", "dois", "duas", "três", "quatro", "dez", "quinze", "vinte",
];

/// What they ask of us beside it, and how a goodbye goes. Whole phrases: their words mean
/// something else elsewhere.
const PHRASES: &[&str] = &[
    // en
    "text me", "send me", "message me", "email me", "please text", "please send", "please email", "send a", "send it to me", "send us", "a text", "by text", "a message", "the message", "text message", "an sms", "by sms", "an email", "by email", "a reminder", "the reminder", "remind me", "the address", "the location", "the directions", "a confirmation", "the confirmation", "the details", "write it down", "note it down", "note that down", "make a note", "put it down", "put me down", "put that down",
    "write that down", "note that", "book it", "book me in", "book that", "book us in", "pencil me in", "lock it in", "lock that in", "go ahead", "please confirm", "confirm it", "keep it", "keep that", "keep the slot", "remember me", "don't forget me", "please remember", "under my name", "in my name", "under the name", "put it under", "put me under", "if anything changes", "if anything comes up", "if something comes up", "if something changes", "if there's a problem", "if there's any problem", "if there are any problems", "if there is a problem", "if you need anything",
    "i'll call again", "i'll call you", "tomorrow", "let me know", "just call me", "call me", "give me a call", "ring me", "see you", "see you then", "see you there", "take care", "have a good", "have a great", "have a nice", "have a lovely", "have a wonderful", "enjoy the rest", "enjoy your", "rest of your", "talk soon", "speak soon", "talk to you soon", "looking forward to it", "looking forward", "look forward to it", "no worries", "no problem", "all the best", "good night", "good day", "good one", "weekend", "for your help", "for the help", "for helping", "for calling", "for your time", "appreciate it", "i appreciate it", "appreciate that", "much appreciated", "very kind", "kind of you", "that's the one", "that's it", "that's all", "spot on", "bang on", "you got it", "you've got it", "got it", "understood", "noted", "exactly right", "all good", "all set",
    "not a problem", "sounds like a plan", "it's a date", "it's a deal", "deal", "done", "suits me", "suits us", "suits me fine", "suits", "happy with that", "that'll do", "that will do", "will do", "can do", "i confirm", "i agree", "agreed", "you too", "same to you", "likewise",
    // es
    "mándeme", "mándame", "envíeme", "envíame", "me manda", "me mande", "me envía", "me envíe", "me manden", "me envíen", "mándenme", "envíenme", "un mensaje", "el mensaje", "un sms", "un whatsapp", "por whatsapp", "un correo", "por correo", "un recordatorio", "recuérdeme", "recuérdamelo", "la dirección", "la ubicación", "la confirmación", "una confirmación", "apúnteme", "apúntame", "apúntelo", "apúntalo", "anóteme", "anótame", "anótelo", "resérvelo", "resérvela", "resérveme", "resérvamela", "resérvemela", "agéndeme", "agéndame", "agéndelo", "póngame", "ponme",
    "a mi nombre", "a nombre de", "si pasa algo", "si surge algo", "si hay algún problema", "si hay algún cambio", "si cambia algo", "le llamo", "vuelvo a llamar", "avíseme", "avísame", "hasta luego", "hasta entonces", "hasta pronto", "hasta mañana", "hasta el", "hasta la vista", "que tenga", "que tengas", "buen día", "buena tarde", "buenas tardes", "buenos días", "buenas noches", "un saludo", "saludos", "un abrazo", "cuídese", "cuídate", "por su ayuda", "por la ayuda", "por todo", "por llamar", "se lo agradezco", "te lo agradezco", "muy amable", "no hay problema", "sin problema", "de verdad", "un excelente", "excelente día", "un lindo", "un bonito", "eso mismo", "ese mismo", "ese es", "ese mero", "esa misma", "eso es", "queda anotado", "queda apuntado", "hecho", "trato hecho", "quedamos así", "en eso quedamos", "quedamos", "me apunto", "me la quedo", "me lo quedo", "todo bien", "todo correcto", "nada más", "eso es todo", "a usted", "a ti",
    // fr
    "envoyez moi", "envoie moi", "m'envoyer", "pouvez m'envoyer", "un message", "le message", "un sms", "par sms", "un texto", "par texto", "un mail", "par mail", "un rappel", "le rappel", "rappelez le moi", "l'adresse", "la confirmation", "une confirmation", "notez le", "notez moi", "note le", "notez ça", "inscrivez moi", "inscris moi", "réservez", "réserve", "mettez moi", "bloquez le", "bloquez ce créneau", "bloquez", "à mon nom", "au nom de", "s'il y a un problème", "s'il y a un souci", "s'il y a quoi que ce soit", "en cas de problème", "en cas de souci", "si quelque chose change", "je vous rappelle", "demain", "prévenez moi", "tenez moi au courant",
    "au revoir", "à bientôt", "à tout à l'heure", "à plus", "à plus tard", "à demain", "à ce moment", "à ce moment là", "à cette heure là", "bonne journée", "bonne soirée", "bonne fin de journée", "bon après midi", "bonne nuit", "belle journée", "pour votre aide", "pour tout", "pour votre appel", "c'est gentil", "c'est très gentil", "c'est très aimable", "de même", "vous aussi", "à vous aussi", "à vous", "à toi", "merci bien", "très gentil", "mille mercis", "ça roule", "c'est noté", "c'est entendu", "c'est bon", "c'est ça", "c'est bien ça", "tout est bon", "c'est tout", "on fait comme ça", "faisons comme ça", "allez y", "marché conclu", "je prends", "je le prends", "impeccable", "nous serons deux",
    // de
    "schicken sie mir", "schick mir", "senden sie mir", "sende mir", "schreiben sie mir", "schreib mir", "eine nachricht", "die nachricht", "eine sms", "per sms", "eine mail", "per mail", "per whatsapp", "eine erinnerung", "die erinnerung", "erinnern sie mich", "erinner mich", "die adresse", "eine bestätigung", "die bestätigung", "tragen sie mich ein", "tragen sie das ein", "tragen sie es ein", "trag mich ein", "notieren sie das", "notieren sie es", "schreiben sie das auf", "schreiben sie mich auf", "buchen sie das", "buchen sie", "reservieren sie", "auf meinen namen", "auf den namen", "falls etwas ist", "falls was ist", "wenn etwas ist", "wenn was ist", "wenn sich etwas ändert", "falls sich etwas ändert", "rufe ich an", "ich rufe an", "melde ich mich", "ich melde mich", "morgen", "noch mal", "nochmal", "geben sie mir bescheid", "sagen sie mir bescheid",
    "auf wiederhören", "auf wiedersehen", "bis dann", "bis dahin", "bis bald", "bis morgen", "bis später", "bis zum", "schönen tag", "einen schönen", "schönen abend", "tag noch", "abend noch", "schönes wochenende", "schönen gruß", "guten tag", "gute nacht", "für ihre hilfe", "für die hilfe", "für alles", "für ihren anruf", "freue mich", "ich freue mich", "freut mich", "ihnen auch", "ihnen ebenso", "ist notiert", "hab ich notiert", "habe ich notiert", "abgemacht", "so machen wir es", "so machen wir das", "machen wir so", "das nehme ich", "nehme ich", "den nehme ich", "alles gut", "alles bestens", "das war's", "das wäre alles", "kein thema", "in ordnung", "geht klar", "passt so", "passt perfekt", "sehr nett", "sehr freundlich", "mach's gut", "machen sie's gut",
    // pt
    "me manda", "me mande", "me mandem", "manda", "mande", "me envia", "me envie", "envie me", "mande me", "envia", "uma mensagem", "a mensagem", "um sms", "por sms", "um whatsapp", "no whatsapp", "pelo whatsapp", "um zap", "um email", "por email", "um lembrete", "o lembrete", "me lembra", "me lembre", "o endereço", "a localização", "a confirmação", "uma confirmação", "pode anotar", "anota", "anote", "anota aí", "pode deixar", "pode marcar", "pode reservar", "marca", "marque", "marca pra mim", "me coloca", "me coloque", "deixa marcado", "deixe marcado", "no meu nome", "em nome de", "se acontecer alguma coisa", "se tiver algum problema", "se houver algum problema", "se surgir alguma coisa", "se mudar alguma coisa", "qualquer coisa", "eu ligo", "eu ligo de novo", "amanhã", "me avisa", "me avise", "avise me",
    "até logo", "até lá", "até mais", "até breve", "até amanhã", "até segunda", "até já", "bom dia", "boa tarde", "boa noite", "bom fim de semana", "tenha um", "tenha uma", "um abraço", "abraço", "abraços", "pela ajuda", "pela atenção", "por tudo", "por ligar", "muito gentil", "de nada", "imagina", "sem problema", "sem problemas", "esse mesmo", "é esse", "isso mesmo", "isso aí", "é isso", "é isso mesmo", "é só isso", "só isso", "fechado", "combinado", "tudo certo", "tá ótimo", "tá certo", "está certo", "fica assim", "fica marcado", "pra você também", "para você também", "o senhor também", "a senhora também", "resto de",
];
/// A name follows: up to three words that nobody listed.
const NAMES: &[&str] = &["put it under", "put me under", "my name is", "my name's", "the name is", "the name's", "under the name", "it's for", "this is", "me llamo", "mi nombre es", "a nombre de", "soy", "je m'appelle", "mon nom est", "au nom de", "c'est pour", "mein name ist", "ich heiße", "ich heisse", "auf den namen", "meu nome é", "me chamo", "em nome de", "aqui é"];

/// Asked to do one of these, put as a question or not, it is a request: "could you email me
/// the address?"
const SENDS: &[&str] = &["send", "email", "text", "message", "remind", "manda", "mande", "mandar", "envía", "envíe", "enviar", "envoyer", "envoyez", "envoie", "schicken", "schickst", "senden", "envia", "envie"];
const SENDS_GLUED: &[&str] = &["傳", "發", "寄", "送って", "送り", "보내"];
/// That is to go to them, not from them: "text me", not "I'll text you".
const TO_ME: &[&str] = &["me", "us", "mir", "uns", "moi", "m", "nous", "nos"];
/// Whom they bring, in those languages, and what makes it a request of theirs.
const PEOPLE_GLUED: &[&str] = &["太太", "老婆", "老公", "媽", "爸", "姊", "姐", "妹", "哥", "弟", "女兒", "兒子", "小孩", "朋友", "家人", "同事", "妻", "夫", "主人", "娘", "息子", "母", "父", "姉", "兄", "友達", "家族", "아내", "와이프", "남편", "딸", "아들", "엄마", "아빠", "언니", "누나", "오빠", "동생", "친구", "가족"];
const ASKED_OF_US_GLUED: &[&str] = &["請", "幫", "麻煩", "記得", "ください", "いただけ", "お願い", "주세요", "주시", "부탁"];

/// The change itself, by its name: that is asked for with a verb, or with a yes.
const NOUNS: &[&str] = &["change", "cancellation", "move", "cambio", "cancelación", "anulación", "changement", "annulation", "report", "änderung", "verschiebung", "absage", "stornierung", "mudança", "alteração", "cancelamento", "remarcação"];
const MOVES: &[&str] = &[
    "move", "moved", "change", "changed", "reschedule", "rescheduled", "switch", "shift", "push", "instead", "old", "original", "earlier", "previous", "from", "one", "cambiar", "cambie", "cambia", "cambiarla", "cambiarlo", "cámbiela", "cámbiala", "cámbielo", "cámbialo", "mover", "mueva", "muévala", "muévelo", "pasar", "pase", "pásela", "pásala", "antigua", "anterior", "vieja", "déplacer", "déplacez", "déplace", "décaler", "décalez", "décale", "changer", "changez", "change", "changeons", "reporter", "reportez", "ancien", "ancienne", "plutôt",
    "verschieben", "verschiebe", "verschieb", "verlegen", "verlege", "ändern", "ändere", "ändert", "umbuchen", "alten", "alte", "alter", "statt", "stattdessen", "mudar", "mude", "muda", "trocar", "troque", "troca", "alterar", "altere", "altera", "remarcar", "remarque", "remarca", "passar", "passe", "passa", "antigo", "antiga", "want", "need", "like", "quiero", "quisiera", "voudrais", "veux", "möchte", "will", "bitte", "quero", "gostaria", "please",
];

/// The same in Chinese, Japanese and Korean, which are read without spaces: the longest
/// first, and what is left between them is what nobody listed.
const GLUED: &[&str] = &[
    // zh, and as it is said in Hong Kong
    "好的", "好啊", "好呀", "好喔", "好哦", "好啦", "好了", "好", "對的", "對啊", "對對", "對", "是的", "是啊", "是", "沒錯", "沒問題", "沒有問題", "當然", "可以", "行", "沒關係", "嗯", "恩", "哦", "喔", "噢", "啊", "呀", "欸", "誒", "哎", "唉", "OK", "okay", "ok", "收到", "了解", "知道了", "我知道了", "明白", "瞭解", "確定", "確認", "就這樣", "就這個", "這樣", "這樣子", "那就", "那", "就", "也", "都", "很", "太", "真的", "非常", "剛好", "正好", "方便", "有空", "得閒", "完美", "太好了", "太棒了", "很好", "沒意見", "約好了", "說好了", "說定了", "一言為定",
    "謝謝", "謝啦", "感謝", "多謝", "感恩", "謝", "辛苦了", "辛苦", "麻煩你們", "麻煩你", "麻煩您", "麻煩了", "麻煩", "拜託了", "拜託你", "拜託您", "拜託", "不好意思", "不客氣", "不會", "客氣了", "您太客氣", "祝你", "祝您", "愉快", "順心", "平安", "週末", "再見", "拜拜", "掰掰", "掰", "拜", "回頭見", "到時見", "到時候見", "到時候", "到時", "屆時", "那天見", "明天見", "後天見", "待會見", "晚點見", "見", "先這樣", "先掛了", "再聯絡", "保重", "你也是", "您也是", "唔該晒", "唔該", "冇問題", "啱", "係", "好呀", "晒",
    "我們", "我", "你們", "你", "您", "妳", "他", "先生", "小姐", "女士", "太太", "老婆", "老公", "我媽", "媽媽", "我爸", "爸爸", "姊姊", "姐姐", "妹妹", "哥哥", "弟弟", "女兒", "兒子", "小孩", "孩子", "朋友", "家人", "同事", "一起", "一個人", "兩個人", "跟", "和", "帶著", "帶",
    "會準時到", "準時", "準點", "會到", "會去", "會來", "會過去", "過去", "過來", "到", "去", "來", "提早", "提前", "早一點", "早點", "早", "幾分鐘", "分鐘", "一點點", "一下", "左右", "一定", "會", "一刻鐘", "半小時", "個", "兩", "三", "五", "十", "十五", "二十",
    "請", "幫我", "幫忙", "記得", "傳個", "傳", "發個", "發", "寄", "給我", "給", "一則", "一封", "簡訊", "訊息", "短信", "信息", "微信", "賴", "郵件", "地址", "定位", "提醒我", "提醒", "通知我", "通知", "確認信", "預約", "約", "訂", "定", "登記", "留著", "留給我", "再傳", "再發", "讓他", "盡快", "記下來", "記下", "記一下", "記著", "記住", "寫下來", "安排", "保留", "留", "位子", "位置", "時段", "時間", "名字", "名下", "用我的", "有事", "有問題", "有什麼問題", "有變動", "有變", "如果", "的話", "再打給我", "再打給你", "再打給您", "再打", "打給我", "打給你", "打給您", "打電話", "打", "聯絡我", "聯絡你", "聯絡您", "聯絡", "電話",
    "這個", "那個", "這", "那個時候", "那時候", "那一天", "咁就", "咁", "朝早", "那天", "當天", "聽日", "後日", "今日", "上晝", "下晝", "晏晝", "啱啱", "嗰個", "嗰", "喇", "㗎", "嘅", "啲", "咗", "confirm", "得空", "天", "沒別的了", "沒事了", "沒有了", "的", "了", "吧", "啦", "囉", "嘍", "咯", "喲", "唷", "耶", "嘛", "哈", "哈哈", "嘿", "呢", "號", "日", "月", "年", "點", "整", "半", "分", "早上", "上午", "中午", "下午", "晚上", "今天", "明天", "後天", "禮拜", "星期", "週", "在", "以", "選", "要", "想要", "改", "成",
    // ja
    "はい", "ええ", "うん", "はーい", "お願いいたします", "お願い致します", "お願いします", "お願いね", "お願い", "よろしくお願いいたします", "よろしくお願いします", "よろしくお願い", "よろしく", "よろしいです", "ありがとうございました", "ありがとうございます", "ありがとう", "どうもありがとう", "どうも", "助かります", "助かりました", "恐れ入ります", "すみません", "了解です", "了解しました", "了解いたしました", "了解", "承知しました", "承知いたしました", "承知", "かしこまりました", "分かりました", "わかりました", "大丈夫です", "大丈夫", "問題ないです", "問題ありません", "問題ない", "問題なし", "間違いないです", "間違いありません", "間違いない", "合ってます", "合っています", "その通りです", "その通り", "そうです", "そう", "結構です", "けっこうです", "完璧です", "完璧", "最高です", "ばっちりです", "ばっちり", "ちょうどいい", "都合がいい", "都合いい", "いいですね", "いいです", "いいよ", "いい", "もちろんです", "もちろん", "ぜひ", "オッケーです", "オッケー", "オーケー", "決まりです", "決まり",
    "失礼いたします", "失礼します", "失礼しました", "さようなら", "さよなら", "またね", "それでは", "では", "じゃあ", "じゃ", "その時に", "その時", "当日", "楽しみにしています", "楽しみにしております", "楽しみです", "楽しみに", "楽しみ", "お会いしましょう", "お会い", "お待ちしています", "お世話になります", "お疲れ様です", "良い一日を", "よい一日を", "良い週末を",
    "伺います", "うかがいます", "お伺いします", "行きます", "行きますね", "行く", "参ります", "まいります", "着きます", "着く", "到着します", "到着", "来ます", "間に合います", "間", "時間通りに", "時間どおりに", "時間通り", "時間厳守で", "早めに", "早く", "少し", "前に", "前", "五分", "十分", "十五分", "分", "ほど", "くらい", "ぐらい", "ちゃんと", "必ず", "妻", "夫", "主人", "娘", "息子", "子供", "子ども", "母", "父", "姉", "妹", "兄", "弟", "友達", "友人", "家族", "一緒に", "連れて", "二人で", "一人で", "持って",
    "ショートメッセージ", "メッセージ", "ショートメール", "メール", "sms", "ライン", "住所", "地図", "場所", "リマインド", "リマインダー", "確認", "送ってください", "送って", "送っていただけますか", "送っておいて", "ください", "下さい", "いただけると", "いただけますか", "いただけます", "嬉しいです", "予約して", "予約", "取って", "入れて", "おいて", "押さえて", "メモして", "書いて", "名前", "名前で", "何かあれば", "何かありましたら", "変更があれば", "あれば", "ありましたら", "連絡します", "ご連絡します", "ご連絡ください", "連絡ください", "連絡して", "ご連絡", "連絡", "電話して", "電話", "教えてください",
    "それで", "それ", "その", "この", "これ", "時間で", "時間", "日時で", "日時", "日", "時", "月", "火", "水", "木", "金", "土", "曜日", "午前", "午後", "朝", "昼", "夜", "明日", "明後日", "今日", "私", "僕", "俺", "こちら", "です", "ます", "でした", "ました", "ございます", "いたします", "します", "して", "ね", "よ", "な", "な", "わ", "の", "は", "が", "を", "に", "で", "と", "も", "へ", "から", "まで", "ので", "あ", "お", "ー", "っ", "ん",
    // ko
    "네네", "네", "넵", "넹", "예예", "예", "응응", "응", "그래요", "그래", "그럼요", "그럼", "맞습니다", "맞아요", "맞아", "맞고요", "좋습니다", "좋아요", "좋아", "좋네요", "괜찮습니다", "괜찮아요", "괜찮아", "됩니다", "돼요", "가능해요", "가능합니다", "물론이죠", "물론입니다", "물론", "당연하죠", "당연히", "알겠습니다", "알겠어요", "알겠", "확인했습니다", "확인했어요", "확인", "문제없습니다", "문제없어요", "문제없", "완벽해요", "완벽합니다", "딱좋아요", "오케이", "정확해요", "정확합니다", "정확히", "그렇습니다", "그렇게", "그대로", "그걸로", "그시간", "그때", "그날",
    "감사합니다", "감사해요", "감사드려요", "감사드립니다", "감사", "고맙습니다", "고마워요", "고마워", "수고하세요", "수고하십니다", "수고", "안녕히계세요", "안녕히", "계세요", "안녕", "봬요", "뵐게요", "뵙겠습니다", "뵙죠", "봐요", "봅시다", "만나요", "들어가세요", "좋은하루", "되세요", "보내세요", "하루", "주말", "끊을게요", "실례합니다", "죄송합니다", "덕분에",
    "갈게요", "가겠습니다", "갈거예요", "갑니다", "갈게", "가요", "가서", "오겠습니다", "올게요", "도착할게요", "도착하겠습니다", "도착", "일찍", "미리", "조금", "좀", "시간맞춰", "시간에맞춰", "맞춰", "늦지않게", "꼭", "제시간에", "정도", "쯤", "전에", "분", "오", "십", "아내", "와이프", "남편", "딸", "아들", "아이", "아이들", "애들", "엄마", "아빠", "어머니", "아버지", "언니", "누나", "오빠", "형", "동생", "친구", "가족", "이랑", "랑", "하고", "같이", "함께", "데리고", "둘이", "혼자",
    "문자메시지", "문자", "메시지", "카톡으로", "카톡", "메일", "이메일", "주소", "위치", "안내", "알림", "보내주세요", "보내주시면", "보내줘요", "보내", "주세요", "주시면", "주시고", "주시는", "주셔서", "주시겠어요", "주실래요", "해주세요", "해주시면", "부탁드려요", "부탁드립니다", "부탁해요", "부탁", "예약해", "예약", "잡아", "적어", "넣어", "이름으로", "이름", "제이름", "으로", "로", "무슨일있으면", "무슨일", "문제있으면", "문제가있으면", "문제", "있으면", "생기면", "변경되면", "연락드릴게요", "연락주세요", "연락", "전화드릴게요", "전화주세요", "전화할게요", "전화", "알려",
    "저희", "저는", "저도", "제가", "저", "제", "우리", "선생님", "사장님", "님", "씨", "이요", "이에요", "예요", "이예요", "입니다", "이고", "이고요", "에요", "요", "은", "는", "이", "가", "을", "를", "에", "도", "만", "의", "아", "어", "음", "아주", "정말", "진짜", "너무", "잘", "시간", "시", "월", "일", "요일", "오전", "오후", "아침", "점심", "저녁", "내일", "모레", "오늘", "할게요", "하겠습니다", "합니다", "해요", "해", "죠", "거예요", "있어요",
];
/// The same as [`COMES`], in those.
const COMES_GLUED: &[&str] = &[
    "會到", "會去", "會來", "會過去", "會準時", "會提早", "會提前", "會早", "我們到", "會帶", "我去", "我過去", "着きます", "行きます", "伺います", "うかがいます", "参ります", "まいります", "到着します", "間に合います", "갈게", "가겠습니다", "갑니다", "도착할게", "도착하겠", "올게요", "오겠습니다", "뵐게요", "뵙겠습니다", "봬요",
];
const NAMES_GLUED: &[&str] = &["我姓", "我叫", "敝姓", "名字是", "我的名字是", "제이름은", "저는", "名前は", "私は"];
const CHANGES_GLUED: &[&str] = &[
    "改期", "改到", "改成", "改為", "改去", "改", "換到", "換成", "換", "移到", "調到", "調整", "更改", "變更", "原本", "原來", "本來", "舊的", "之前", "那一個", "那筆", "取消掉", "取消", "掉", "把", "変更してください", "変更して", "変更", "だけ", "移して", "移動", "ずらして", "前の", "元の", "キャンセルしてください", "キャンセルして", "キャンセル", "取り消してください", "取り消して", "取り消し", "変えて",
    "변경해", "변경", "바꿔", "바꾸", "옮겨", "미뤄", "당겨", "기존", "원래", "취소해", "취소할게요", "취소", "거", "것", "걸", "그거", "싶어요", "싶습니다",
];

struct Known {
    words: std::collections::HashSet<String>,
    changes: std::collections::HashSet<String>,
    nouns: std::collections::HashSet<String>,
    phrases: Vec<String>,
    comes: Lists,
    sends: Lists,
    send_words: std::collections::HashSet<String>,
    people: std::collections::HashSet<String>,
    to_me: std::collections::HashSet<String>,
    names: Vec<String>,
    glued: Vec<String>,
    glued_changes: Vec<String>,
    names_glued: Vec<String>,
    takes: Vec<String>,
}

/// The longest first, folded, each with a space at both ends.
fn phrases(lists: &[&[&str]]) -> Vec<String> {
    let mut v: Vec<String> = lists.concat().iter().map(|w| fold_spaced(w)).collect();
    v.sort_by_key(|w| std::cmp::Reverse(w.len()));
    v
}

static KNOWN: LazyLock<Known> = LazyLock::new(|| {
    let yes: &[&[&str]] = &[YES_FIRST, YES, YES_WITHOUT_TIME, YES_ALONE, YES_WITH_NO, YES_LIGHT, YES_SHORT];
    let own: Vec<&str> = YES_FIRST_IN.iter().map(|(w, _)| *w).collect();
    let answers: Vec<&str> = ANSWERS.iter().flat_map(|(_, list)| list.iter().copied()).collect();
    let single = |list: &[&[&str]]| -> Vec<String> { list.concat().iter().map(|w| fold_spaced(w).trim().to_string()).filter(|w| !w.contains(' ')).collect() };
    let mut words_known = words(&[LIGHT, LEAD, NEUTRAL, COMES_HOW, NUMBERS]);
    words_known.extend(single(yes));
    words_known.extend(own.iter().map(|w| w.to_string()));
    Known {
        words: words_known,
        changes: words(&[MOVES, CANCEL, CANCEL_LIGHT]),
        nouns: words(&[NOUNS]),
        phrases: phrases(&[&yes.concat(), COMES, PHRASES, SUITS, MY_MISTAKE]),
        comes: Lists::of(COMES, COMES_GLUED),
        sends: Lists::of(SENDS, SENDS_GLUED),
        send_words: words(&[SENDS]),
        people: words(&[PEOPLE]),
        to_me: words(&[TO_ME]),
        names: phrases(&[NAMES]),
        glued: glued(&[GLUED, YES_WITH_NO_GLUED, SUITS_GLUED, MY_MISTAKE_GLUED, PARTICLES, &answers].concat()),
        glued_changes: glued(&[GLUED, YES_WITH_NO_GLUED, SUITS_GLUED, MY_MISTAKE_GLUED, PARTICLES, &answers, CHANGES_GLUED, CANCEL_LIGHT_GLUED].concat()),
        names_glued: glued(NAMES_GLUED),
        takes: glued(&[GLUED, YES_WITH_NO_GLUED, SUITS_GLUED, MY_MISTAKE_GLUED, PARTICLES, &answers, TAKES_GLUED].concat()),
    }
});

/// What the yes would be to.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) enum To {
    Set,
    Move,
    Cancel,
}

/// How an answer is made up.
#[derive(Debug, Default, Clone, Copy, PartialEq)]
pub(super) struct Shape {
    /// It begins with a yes.
    pub(super) yes: bool,
    /// They say that they come.
    pub(super) comes: bool,
    /// They said yes and asked something in the same breath: "perfect, could you email me
    /// the address?"
    pub(super) then_asks: bool,
    /// They say the time.
    pub(super) timed: bool,
    /// Up to the sentence with the answer in it there is no more than a word nobody listed
    /// in a clause, and no question to somebody else.
    pub(super) clean: bool,
    /// They ask for it to be cancelled or moved, in a clause with nothing else in it.
    pub(super) commands: bool,
}

/// `said` answers the question `ai` about `at`. `before`: what was said on the call until
/// that was asked for the first time, whose words are known (a name, what it is for).
/// `several`: other times were put to them with it.
pub(super) fn read(before: &str, said: &str, at: NaiveDateTime, to: To, several: bool, lang: Option<Lang>) -> Shape {
    let k = &*KNOWN;
    let mut out = Shape { clean: true, ..Shape::default() };
    let earlier: std::collections::HashSet<String> = fold_spaced(before).split_whitespace().filter(|w| w.chars().count() > 3).map(str::to_string).collect();
    let earlier_glued = fold_compact(before);
    let mut done = false;
    for s in sentences(said, at, lang) {
        let asks_us = || CANCEL_WORDS.requests.is_in(&fold_spaced(s.text), &fold_compact(s.text)) || k.sends.is_in(&fold_spaced(s.text), &fold_compact(s.text));
        let says_time = |c: &Clause| crate::booking::names_time(&c.text, at) || (c.pieces.is_none() && c.tokens.len() < c.spaced.split_whitespace().count());
        if s.asks {
            if done {
                continue;
            }
            let left = |c: &Clause| rest(c, &earlier, &earlier_glued, at, to, several, true);
            let more: usize = s.clauses.iter().skip(1).map(left).sum();
            let first = s.clauses.first().map_or(0, left);
            // "Yes, right?" asks for what they were asked.
            if s.clauses.len() > 1 && begins_with_yes(&s.clauses[0]) && (asks_us() || more > 0) {
                (out.yes, out.then_asks, done) = (true, true, true);
                out.clean &= first < 2;
                continue;
            }
            // "Thursday at half past eleven? That will do." But "Mum, does ten suit you? Fine,
            // then" was said to somebody else.
            let only_time = s.clauses.iter().all(|c| c.is_only_time(false) || c.spaced.split_whitespace().all(|w| WORDS.lead.contains(w)));
            out.clean &= asks_us() || (only_time && s.clauses.iter().any(says_time));
            continue;
        }
        let mut answered = false;
        for c in &s.clauses {
            let yes = c.says_yes();
            let comes = k.comes.is_in(&c.spaced, &c.compact);
            if !done && !answered {
                out.yes |= yes && begins_with_yes(c);
            }
            // The noun alone asks for nothing: "the change waits for school to end".
            let wants = out.yes || yes;
            let left = rest(c, &earlier, &earlier_glued, at, to, several, wants);
            let timed = left < 2 && says_time(c);
            if !done {
                out.comes |= comes;
                out.timed |= timed;
                out.clean &= left < 2;
            }
            out.commands |= left == 0 && (c.cancels() || speaks_of_moving(&c.text)) && !c.says_no();
            answered |= yes || comes || timed;
        }
        done |= answered;
    }
    out
}

/// 「應該可以」, 「我想可以」: that is how one says that one is not sure.
const SOFT_GLUED: &[&str] = &["應該", "我想", "我覺得", "大概", "可能", "たぶん", "多分"];

/// They only show that they listen, as far as the words go: 「はい、はい」, "uh-huh".
pub(super) fn only_listens(said: &str) -> bool {
    const SOUNDS: &[&str] = &["はいはい", "はいはいはい", "うんうん", "うん", "ええええ", "네네", "네네네", "응응", "응", "예예", "嗯嗯", "嗯", "uhhuh", "mhm", "mmhmm", "ajá", "uhum"];
    let said = fold_compact(said);
    SOUNDS.iter().any(|w| said == fold_compact(w))
}

/// The clause has its yes before anything else.
pub(super) fn begins_with_yes(c: &Clause) -> bool {
    if let Some(pieces) = &c.pieces {
        let soft = || SOFT_GLUED.iter().any(|w| c.compact.starts_with(&fold_compact(w)));
        return pieces.first().is_some_and(|p| answers(p)) && !soft();
    }
    let w = &*WORDS;
    let mut list: Vec<&str> = c.spaced.split_whitespace().collect();
    while list.len() > 1 && w.lead.contains(list[0]) {
        list.remove(0);
    }
    let from = format!(" {} ", list.join(" "));
    let first = |l: &Lists| l.words.iter().any(|y| from.starts_with(y.as_str()));
    c.says_si() || first(&w.first) || first(&w.yes) || first(&w.with_no) || first(&w.short) || list.first().is_some_and(|t| w.yes_light.contains(*t) || YES_FIRST_IN.iter().any(|(y, _)| y == t)) || w.thai.glued.iter().any(|y| c.compact.starts_with(y.as_str()))
}

/// The first clause of `said` is a yes to the cancelling `ai` asked about, and nothing else.
pub(super) fn begins_plainly(ai: &str, said: &str, at: NaiveDateTime, lang: Option<Lang>) -> bool {
    let earlier = fold_spaced(ai).split_whitespace().filter(|w| w.chars().count() > 3).map(str::to_string).collect();
    sentences(said, at, lang).first().filter(|s| !s.asks || s.clauses.len() > 1).and_then(|s| s.clauses.iter().find(|c| !adds_nothing(c))).is_some_and(|c| c.says_yes() && begins_with_yes(c) && rest(c, &earlier, &fold_compact(ai), at, To::Cancel, false, true) < 2)
}

/// "I", "well": only the way to an answer.
fn adds_nothing(c: &Clause) -> bool {
    match &c.pieces {
        Some(pieces) => pieces.iter().all(|p| all_of(p, &[&WORDS.fillers])),
        None => !c.says_yes() && c.spaced.split_whitespace().all(|t| WORDS.light.contains(t) || WORDS.lead.contains(t)),
    }
}

/// It has the change or the cancellation in it by name.
pub(super) fn names_change(c: &Clause) -> bool {
    c.spaced.split_whitespace().any(|w| KNOWN.nouns.contains(w))
}

pub(super) fn is_number(w: &str) -> bool {
    NUMBERS.iter().any(|n| fold_spaced(n) == fold_spaced(w))
}

/// How many words of the clause nobody listed; of Chinese, Japanese and Korean, how many
/// characters.
fn rest(c: &Clause, earlier: &std::collections::HashSet<String>, earlier_glued: &str, at: NaiveDateTime, to: To, several: bool, wants: bool) -> usize {
    let k = &*KNOWN;
    let hangul = c.compact.chars().any(|c| matches!(c as u32, 0x1100..=0x11FF | 0xAC00..=0xD7A3));
    if c.pieces.is_some() || hangul {
        let pieces: Vec<String> = c.pieces.clone().unwrap_or_else(|| vec![fold_compact(&cut_time(&c.spaced, at))]);
        let list = if to != To::Set { &k.glued_changes } else if several { &k.takes } else { &k.glued };
        let left = pieces.iter().map(|p| left_of(p, list, &k.names_glued, earlier_glued)).sum::<usize>();
        // "My wife will send it to me": then it waits for her.
        let of = |list: &[&str]| list.iter().any(|w| c.compact.contains(&fold_compact(w)));
        let waits = of(PEOPLE_GLUED) && of(SENDS_GLUED) && !of(ASKED_OF_US_GLUED);
        // An ending nobody thought of.
        return usize::from(waits) * 2 + if hangul { left.saturating_sub(1) * 2 } else { left };
    }
    let mut text = c.spaced.clone();
    for p in k.names.iter().chain(&k.phrases) {
        while let Some(i) = text.find(p.as_str()) {
            text.replace_range(i..i + p.len(), " ");
        }
    }
    let named = k.names.iter().find_map(|n| c.spaced.find(n.as_str()).map(|i| c.spaced[i + n.len()..].split_whitespace().take(3).map(str::to_string).collect::<Vec<_>>())).unwrap_or_default();
    let to_me = c.spaced.split_whitespace().any(|w| k.to_me.contains(w));
    let sends = c.spaced.split_whitespace().any(|w| k.send_words.contains(w));
    let minutes = c.spaced.split_whitespace().any(|w| w.starts_with("min"));
    let left = text
        .split_whitespace()
        .filter(|w| {
            let known = k.words.contains(*w) || (to_me && k.send_words.contains(*w)) || (!sends && k.people.contains(*w)) || is_time_word(w, at) || earlier.contains(*w) || named.iter().any(|n| n == w);
            let changes = to != To::Set && (k.changes.contains(*w) || is_day_or_hour(w)) && (wants || !k.nouns.contains(*w));
            let chosen = several && (WORDS.takes.contains(*w));
            !(known || changes || chosen || (minutes && w.chars().all(|c| c.is_ascii_digit())))
        })
        .count();
    // "I'll text you": it waits for that.
    left + usize::from(sends && left > 0)
}

/// A weekday, a month or a number: with a move the time it was is said as well. Another
/// time than those two is looked for elsewhere.
fn is_day_or_hour(w: &str) -> bool {
    w.chars().all(|c| c.is_ascii_digit()) || (1..=14).any(|d| chrono::NaiveDate::from_ymd_opt(2024, 1, d).and_then(|d| d.and_hms_opt(d.day() % 12, 0, 0)).is_some_and(|t| is_time_word(w, t)))
}

fn left_of(text: &str, known: &[String], names: &[String], earlier: &str) -> usize {
    let (mut rest, mut left) = (text, 0);
    while let Some(c) = rest.chars().next() {
        if let Some(next) = begins(rest, names) {
            // The name itself, up to three characters.
            rest = next.char_indices().nth(3).map_or("", |(i, _)| &next[i..]);
        } else if let Some(next) = begins(rest, known) {
            rest = next;
        } else if let Some(n) = said_before(rest, earlier) {
            rest = &rest[n..];
        } else {
            left += usize::from(c.is_alphanumeric());
            rest = &rest[c.len_utf8()..];
        }
    }
    left
}

/// How many bytes at the beginning of `text`, two characters or more, were said before.
fn said_before(text: &str, earlier: &str) -> Option<usize> {
    let ends: Vec<usize> = text.char_indices().map(|(i, c)| i + c.len_utf8()).take(8).collect();
    ends.into_iter().skip(1).rev().find(|n| earlier.contains(&text[..*n]))
}
