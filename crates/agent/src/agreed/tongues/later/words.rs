// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

//! What [`super`] puts together, for each language: one list to a line, `*` for any ending or
//! beginning of a word. Only what they say of themselves goes into `ring`, `tell` and `conf`:
//! "text me to confirm" asks for something.
//!
//! - `ring`: they will ring, write or come back to it.
//! - `firm`: to confirm, for sure, an answer, whether they come.
//! - `tell`: they will tell or answer.
//! - `conf`: they confirm or decide; by itself, or with a day, that is a yes ("I confirm for
//!   tomorrow").
//! - `when`: later, again. `day`: tonight, tomorrow, in a few days.
//! - `not`, `sure`: "not" and, a few words on, "decided", "confirmed", "certain yet"; with
//!   `last` the "not" comes after it.
//! - `mull`: they think about it. `park`: it is to stay open.
//! - `there`: when they arrive, or when they are late. `ask`: asked of this side.

pub(super) const LATER: &[(&str, &str)] = &[
    // ----- the core languages
    ("en", "ring: i'll call, i will call, i'll ring, call you, call back, call again, ring you, ring back, phone you, phone back, i'll phone, give you a ring, give you a call, give you a shout, give you a bell, get back, drop you a line, drop you a text, drop you a message, text you, i'll text, message you, i'll message, email you, be in touch, get in touch, come back to you, going to call, need to call, have to call, buzz you
firm: to confirm, and confirm, to say yes, say if, say whether, for sure, for certain, final answer, firm answer, definite answer, proper answer, definite yes, firm it up, finalize, finalise, tell you if, tell you whether, tell you yes, know if, know whether, if i'm coming, whether i'm coming
tell: tell you, let you know, give you an answer, give you a definite, give you a firm, give you a final, give you a proper, give you a yes, answer you, say yes or no
conf: i'll confirm, i will confirm, confirm with you, confirm it with you, i'll decide, decide, make up my mind, finalize it, finalise it, i can confirm
when: later, again, afterwards, some other time, nearer the time, closer to the time, closer to the day, once i, when i know, in a bit, in a while, in a few days, in a couple of days, down the line, after that
day: tomorrow, tonight, this evening, this afternoon, next week, over the weekend, in a day or two, by the end of the week, by monday, by tuesday, by wednesday, by thursday, by friday, by saturday, by sunday
not: not, t, never, nothing
sure: sure yet, certain yet, decided, committed, commit, settled, say yet, say for sure, say for certain, promise, promise anything, a hundred percent, 100 percent, one hundred percent, made my mind, made up my mind, set in stone, confirmed, confirm yet, confirm it, confirm right now, confirm now, confirm at the moment, know yet, know for sure, tell yet, tell for sure, final, finalized, definite
mull: mull it over, mull over, think on it, sleep on, some thought, think about it, think it over, time to think, have a think, ponder, weigh it, weigh up, see how the week, see how my
park: park that, park it, pencil it, pencil that, pencil me, pencilled, penciled, leave it for now, leave that for now, leave it for the moment, leave it hanging, leave it up in the air, up in the air, keep it on hold, put it on hold, put that on hold, don't confirm, before i say yes, before i commit, as a maybe, nothing's certain, nothing certain, nothing is certain, nothing's definite, nothing definite, nothing's confirmed, keep it loose, don't lock, don't put me down yet, don't finalize, hold off on
there: arrive, arrived, outside, late, get there, i'm there, there early, door, on my way, parked, downstairs, nearby, if anything
ask: text me, send me, call me, ring me, email me, you'll, you will, could you, can you, would you, remind me, tell me, let me know"),
    ("es", "ring: le llamo, te llamo, les llamo, os llamo, la llamo, lo llamo, yo llamo, llamo luego, llamo otra, llamo mañana, llamo después, llamo más tarde, llamo de nuevo, llamo esta, llamaré, vuelvo a llamar, volveré a llamar, le marco, te marco, les marco, vuelvo a marcar, marcaré, le escribo, te escribo, les escribo, escribiré, le hablo, te hablo, me comunico, me comunicaré, me pongo en contacto, le contacto, telefoneo, le devuelvo la llamada, voy a llamar
firm: confirmar, confirmando, confirmarlo, confirmarle, confirmarla, confirmarles, confirmarte, confirmo, decirle si, decirte si, decirles si, decir si, si de verdad, si voy, si puedo, con certeza, con seguridad, a ciencia cierta, respuesta, definitivo, definitiva, una confirmación, la confirmación, para decirle, para decirles, para decirte
tell: le digo, te digo, les digo, os digo, le diré, te diré, les diré, le aviso, te aviso, les aviso, le avisaré, te avisaré, les avisaré, una respuesta, la respuesta, le contesto, te contesto, les contesto, contestaré, le respondo, te respondo, le confirmaré, les confirmo, le informo
conf: confirmo, decido, decidiré, lo decidimos, concreto, concretamos, lo cierro, lo cerramos
when: luego, después, más tarde, más adelante, otra vez, de nuevo, en unos días, en un rato, al rato, cuando sepa, en otro momento, más cerca
day: mañana, esta noche, esta tarde, por la noche, la semana que viene, la próxima semana, pasado mañana, en un par de días
not: no, nada, tampoco
sure: seguro si, segura si, seguro todavía, segura todavía, seguro aún, segura aún, tengo claro, decidido, decidida, confirmado, confirmada, confirmar todavía, confirmar aún, confirmar ahora, confirmarlo, confirmarle, confirmarles, asegurar, asegurarle, prometo, comprometo, comprometerme, es seguro, sé si, sé todavía, sé aún, definitivo, es firme, cerrado, dé por hecho, des por hecho, den por hecho
mull: pensarlo, pensármelo, lo pienso, me lo pienso, darle una vuelta, darle vueltas, reflexionar, meditarlo, déjeme pensar, déjame pensar, tengo que pensar, lo estoy pensando, me lo estoy pensando
park: en pausa, dejarlo en espera, déjelo en espera, déjalo en espera, en el aire, déjelo pendiente, déjalo pendiente, dejarlo pendiente, lo dejo pendiente, lo dejamos pendiente, está por confirmar, queda por confirmar, no lo apunte, no me apunte todavía, no lo dé por, no lo des por, no lo reserve todavía, no confirme todavía, no confirmes todavía, a medias
there: llegue, llego, llegar, llegando, voy tarde, puerta, fuera, afuera, cerca, camino, abajo, retraso
ask: me manda*, me mande*, me envía*, me envíe*, mándeme, mándame, mándenme, envíeme, envíame, me avisa*, me llama*, me confirma*, me escribe*, avíseme, avísame, ustedes"),
    ("fr", "ring: je vous rappelle, je te rappelle, je rappelle, je rappellerai, je vous rappellerai, je vous appelle, je t'appelle, je vous recontacte, je reviens vers vous, reviens vers vous, je repasse un coup, un coup de fil, un petit coup de fil, je vous écris, je vous envoie, je retéléphone, je vous retéléphone, vais rappeler, vais vous rappeler
firm: confirmer, confirmation, réponse, pour vous dire, pour te dire, dire si, savoir si, définitif, définitive, avec certitude, à coup sûr, si je viens
tell: je vous dis, je te dis, je vous dirai, je te dirai, je vous redis, vous dire, je vous donne une réponse, vous donner une réponse, vous donnerai une réponse, je vous réponds, je vous répondrai, je vous tiens au courant, je vous préviens, je vous fais savoir
conf: je confirme, je vous confirme, je vous confirmerai, je décide, je déciderai, me décider, me décide, on verra
when: plus tard, après, ensuite, à nouveau, de nouveau, encore une fois, dans quelques jours, une prochaine fois, dès que je sais, quand je saurai, un autre moment, d'ici là
day: demain, ce soir, cet après midi, la semaine prochaine, dans la semaine, ce week end, après demain
not: pas, rien, jamais
sure: décidé, décidée, sûr encore, sûre encore, encore sûr, encore sûre, sûr de pouvoir, sûre de pouvoir, certain de pouvoir, certaine de pouvoir, confirmé, confirmer encore, confirmer maintenant, confirmer tout de suite, vous confirmer, promets, m'engager, m'engage, définitif, fixé, fixée, garantir, vous dire, le dire
mull: y réfléchir, y réfléchis, y réfléchisse, réfléchir encore, j'y pense, j'hésite, laissez moi quelques jours, laissez moi réfléchir, le temps de réfléchir, je vais y penser
park: en suspens, en attente, on laisse ouvert, à confirmer, sous réserve, ne notez pas encore, ne réservez pas encore, ne validez pas, ne confirmez pas, ne le notez pas, mettez le au crayon, sans engagement
there: arrive, arriverai, arrivée, devant, porte, retard, en bas, en route, sur place
ask: vous m'envoyez, vous m'enverrez, envoyez moi, m'envoyer, vous me confirmez, me confirmer, vous me rappelez, rappelez moi, me rappeler, dites moi, tenez moi"),
    ("de", "ring: rufe, ruf, anrufen, melde, melden, meld, durchklingeln, klingle, schreibe, zurückrufen, zurückmelden, komme nochmal auf sie zu, komme noch mal auf sie zu, gebe rückmeldung
firm: bestätigen, zu bestätigen, bestätigung, bestätige, bescheid, zusage, zuzusagen, zusagen, antwort, endgültig, endgültige, definitiv zu, sicher zu sagen, fix zu machen, festzumachen, ob ich komme, ob es klappt, ob es geht, ob es wirklich
tell: sage ihnen, sag ihnen, sage dir, sag dir, sage bescheid, sag bescheid, gebe ihnen, geb ihnen, gebe bescheid, geb bescheid, bescheid geben, bescheid sagen, feste zusage, gebe dir bescheid, lasse es sie wissen, lass es sie wissen
conf: bestätige, entscheide, entscheiden, mich entscheiden, sage zu, zusagen
when: später, nochmal, noch mal, noch einmal, nochmals, dann noch, wieder, danach, nachher, in ein paar tagen, wenn ich mehr weiß, sobald ich mehr weiß, bei gelegenheit, erneut
day: morgen, heute abend, am abend, heute nachmittag, nächste woche, am wochenende, übermorgen, die tage
not: nicht, noch nicht, nichts, nie, kein, keine, ned, net, nid, nöd, nit
sure: entschieden, entschied*, entschedt, entscheiden, festlegen, festgelegt, zusagen, versprechen, bestätigen, bestätigt, sicher sagen, sicher ob, genau sagen, hundertprozentig, hundert prozent, 100 prozent, fix, fest zusagen, fest einplanen, garantieren, verbindlich, definitiv, noch sicher, ganz sicher
mull: überlegen, überleg, überlege, drüber schlafen, darüber schlafen, drüber nachdenken, darüber nachdenken, durch den kopf gehen, mir gedanken, schau erst, schaue erst, mal schauen wie
park: in der schwebe, unter vorbehalt, offen lassen, vormerken aber, auf eis, nur mit bleistift, noch nicht fix, noch nichts fix, tragen sie es noch nicht, tragen sie mich noch nicht, noch nicht zu
there: ankomme, angekommen, tür, unten, später komme, verspäte*, unterwegs, vor ort, wenn etwas, falls etwas, davor stehe
ask: schicken sie mir, schick mir, melden sie sich, rufen sie mich, geben sie mir, sagen sie mir, können sie mir, könnten sie mir, sie mir"),
    ("pt", "ring: eu ligo, ligo mais, ligo depois, ligo de novo, ligo logo, ligo outra, ligo novamente, ligo de volta, ligo amanhã, te ligo, lhe ligo, vos ligo, ligo pra, ligo para vocês, ligo para si, ligarei, vou ligar, volto a ligar, volto a telefonar, torno a ligar, telefono, telefonarei, eu retorno, te retorno, retorno a ligação, retorno depois, entro em contato, entro em contacto, mando mensagem, eu mando, te mando, dou um toque, dou uma ligada, dou um alô, te chamo, falo consigo
firm: confirmar, confirmando, confirmação, confirmo, a certeza, certeza, resposta, definitivo, definitiva, dizer se, dizer ao certo, saber se, para dizer, pra dizer, se vou mesmo, se dá mesmo
tell: eu digo, te digo, lhe digo, vos digo, digo te, digo lhe, te falo, lhe falo, eu falo, eu aviso, te aviso, lhe aviso, aviso te, aviso lhe, aviso vocês, avisarei, dou a resposta, dou uma resposta, dou resposta, te dou a, dou a certeza, respondo, te respondo, responderei
conf: confirmo, eu decido, decido, decidirei, vou decidir, resolvo, a gente decide, a gente fecha
when: depois, mais tarde, mais logo, mais para a frente, mais pra frente, de novo, novamente, outra vez, daqui a pouco, daqui a uns dias, daqui uns dias, quando souber, em breve, noutra altura
day: amanhã, hoje à noite, logo à noite, à noite, semana que vem, próxima semana, na semana que vem, fim de semana, depois de amanhã
not: não, nada, nem
sure: decidi, decidido, decidida, certeza ainda, certeza se, a certeza, tenho certeza, confirmado, confirmar ainda, confirmar agora, confirmar já, te confirmar, lhe confirmar, garantir, garanto, prometo, comprometer, definitivo, é certo, está certo ainda, está fechado, sei se, sei ainda, dar certeza
mull: pensar melhor, pensar nisso, vou pensar, preciso pensar, preciso de pensar, pensar um pouco, refletir, estou pensando, estou a pensar, amadurecer a ideia, ver com calma
park: segura um pouco, segura aí, em suspenso, em espera, em standby, fica pendente, deixa pendente, deixe pendente, fica por confirmar, está por confirmar, a confirmar ainda, não anota ainda, não anote ainda, não confirme ainda, não confirma ainda, no ar, deixa quieto por enquanto
there: chegar, chego, cheguei, chegando, porta, atrasar, atrasado, atrasada, atraso, a caminho, perto, lá em baixo, lá embaixo, qualquer coisa
ask: me manda, me mandam, me mande, manda me, mandem me, mandam me, me avisa, me avise, me liga, me ligue, me confirma, me confirme, me envia, me envie, vocês me, pode me, podem me, podem"),
    ("zh", "ring: 再打, 打電話, 打返, 打來, 打過來, 打過去, 打給你, 打給您, 打俾你, 打畀你, 撥一通, 撥個電話, 撥電話, 再撥, 致電, 再聯絡, 再聯繫, 聯絡你, 聯絡您, 聯繫你, 聯繫您, 覆你, 回你, 回您, 回覆你, 回覆您, 回電, 通知你, 通知您, 告訴你, 告訴您, 跟你說, 跟您說, 跟你講, 跟您講, 同你講, 話你知, 話你聽
firm: 確認, 確定, 講實, 講定, 說定, 敲定, 定案, 準信, 準數, 準一點, 答覆, 答案, 決定, 落實, 要不要去, 要不要來, 去不去, 來不來, 去唔去, 嚟唔嚟, 能不能去, 能不能來, 行不行, 得唔得
tell: 跟你們確認, 跟你們確定, 跟你確認, 跟你確定, 跟您確認, 跟您確定, 跟你們說, 跟你們講, 同你哋講, 同你確認, 給你們答案, 再跟你說, 再跟您說, 再跟你講, 再跟您講, 再同你講, 跟你說, 跟您說, 告訴你, 告訴您, 通知你, 通知您, 回覆你, 回覆您, 回你, 回您, 覆你, 話你知, 話返你知, 給你答覆, 給您答覆, 給你們答覆, 給個答覆, 準信, 講實, 有辦法講, 有辦法說, 才能講, 才能說, 才能跟你, 才能給你, 先話到你知
conf: 決定, 做決定, 確認, 考慮, 定奪
when: 好了再, 完了再, 完再, 好再, 了再, 之後再, 之後先, 之後, 晚點, 晚一點, 晚些, 回頭, 遲啲, 遲些, 到時, 過幾天, 過兩天, 過兩日, 改天, 稍後, 後面再, 以後
day: 今晚, 晚上, 明天, 明後天, 這兩天, 聽日, 後天, 後日, 下禮拜, 下星期, 下週, 下周, 週末, 周末, 今日之內
not: 還不能, 還不, 還沒辦法, 沒辦法, 無法, 未能, 仲未
sure: 答覆, 肯定, 保證, 百分之百, 準信, 傾好, 諗好
mull: 商量完, 商量一下, 想清楚, 考慮一下, 考慮看看, 考慮考慮, 再考慮, 考慮下, 考慮多, 諗清楚, 諗諗, 諗住先, 想多兩日, 傾掂, 傾好先, 商量好再, 斟酌, 猶豫, 拿不定主意, 三心兩意
park: 再決定, 再做決定, 再作決定, 先不要確認, 先不要確定, 先不要定, 先別定, 先別給我定, 先別幫我定, 先不要約死, 先別確認, 先別確定, 先別約死, 先不確認, 先唔好確認, 唔好落實住, 先抓這個, 先抓個, 先擱, 不算數, 不一定算, 不敢保證, 不敢打包票, 不能保證, 唔敢擔保, 說不準, 講唔定
there: 到了, 到咗, 快到, 到的時候, 到樓下, 遲到, 晚到, 門口, 樓下, 有事, 有問題, 有變
ask: 給我, 跟我, 同我, 俾我, 畀我, 幫我, 替我, 你們再, 你再, 您再, 你哋再, 麻煩你們, 請你, 請您"),
    ("ja", "ring: 電話し, 電話さ, 電話いた, 電話で, お電話, 電話入れ, 連絡し, 連絡さ, 連絡いた, ご連絡, 連絡入れ, かけ直, かけなお, 折り返
firm: 正式に, 正式な, 返事, 確定, 決め, 決ま, はっきり, 確認, 本決まり, 確実, 行けるかどうか, 行けるか
tell: 返事し, 返事さ, 返事いた, お返事, お伝えし, お知らせし, 回答し
conf: 決め, 検討, 確認し, 確認さ, 判断し, 判断さ
when: また, あとで, 後で, 後ほど, のちほど, 改めて, あらためて, もう少し, もうちょっと, もう一度, もう一回, 後日, 追って, 近くなったら, 近くなってから
day: 夜, 今晩, 明日, 来週, 週末, 夕方, 数日, 二三日
not: まだ, なかなか, いまいち, 今のところ, 今は
sure: 確定, 決ま, 決め, はっきり, 読めな, 読めませ, 見えな, 何とも, なんとも, 未定, 約束でき, 断言
mull: 検討させ, 検討し, 検討中, 考えさせ, 考えます, 考えてみ, 考えたい, 考え中, てみないと, でみないと, ないと何とも, ないとなんとも, ないと分か, ないとわか, ないと決め, ないとはっきり, 相談してから, 相談してみ, 迷ってい, 迷って, 悩んで
park: 保留に, 保留で, 保留し, 確定じゃな, 確定ではな, 仮で, 仮押さえ, 予約はまだ, まだ予約は, いったん待, 一旦待, 一旦置, いったん置, 白紙に
there: 着いた, 着いて, 着き, 着く, 到着, 遅れ, 近くに, 近くま, 何かあ
ask: いただけ, ください, 下さい, もらえ, くれ, いただいて, いただき, お願いでき"),
    ("ko", "ring: 전화드, 전화할, 전화하, 전화해, 전화로, 연락드, 연락할, 연락하, 연락해, 문자드, 문자할
firm: 확답, 확실, 확정, 결정, 정확히, 정확하게, 알려드, 말씀드, 갈지, 갈수있는지, 될지, 할지, 답드, 답을드, 최종
tell: 말씀드릴, 말씀드리, 말씀드려, 알려드, 답드, 답을드, 답변드, 확답
conf: 결정할, 결정하, 결정해, 확정할, 확정하, 정할게, 정해서, 생각해, 고민해
when: 나중에, 다시, 이따, 조금더, 좀더, 있다가, 며칠, 천천히, 그때가서, 추후, 다음에
day: 저녁, 오늘밤, 밤에, 내일, 다음주, 주말, 모레, 하루이틀
not: 아직
sure: 확실, 확정, 결정, 정하, 정해, 정한, 못정, 마음을, 마음의, 모르
mull: 고민해, 고민좀, 고민중, 고민하고, 고민되, 생각해볼, 생각해보, 생각할시간, 상의해보, 상의하고, 상의좀, 확실하지가, 확실하지는, 확실하진, 확실치, 장담은, 장담못, 장담을, 갈수있을지, 할수있을지, 될지모르, 갈지모르
park: 보류, 일단킵, 예약은아직, 확정은나중, 확정은아직, 확정짓지, 잡지말아, 예약하지말고, 가예약, 임시로
there: 도착, 늦으, 늦을, 늦게, 근처, 앞에서, 무슨일, 문제생기
ask: 주세요, 주시, 주실, 주면, 줘"),
    // ----- Arabic script, Hebrew
    ("ar", "ring: هكلمك, هكلمكم, هكلمكو, حكلمك, هتصل, حتصل, هاتصل, سأتصل, راح أتصل, رح أتصل, بتصل, بتصل عليك*, أتصل بك, أتصل بكم, أتصل عليكم, أتصل عليك, أتصل فيك*, هرجع أكلمك*, أرجع أكلمك*, أرجع أتصل, أرجع أدق, بدق عليك*, أدق عليك*, أكلمك, أكلمكم, أتواصل معك*, سأتواصل, هبعتلك*, نتصل بكم, هرن عليك*, نهضر معاك, نعيط ليك, نعيطلك
firm: أأكد, أؤكد, اكد, لأؤكد, للتأكيد, عشان أأكد, أكيد إذا, نهائي, النهائي, نهائيا, الرد النهائي, القرار, جواب, الجواب, بالظبط, بالضبط, أقولك*, أقول لك*, أبلغك*, أخبرك*, نأكد
tell: أقولك*, أقول لك*, هقولك*, هقول لك*, بقولك*, بقول لك*, أخبرك*, سأخبرك*, بخبرك*, هبلغك*, أبلغك*, سأبلغك*, أعطيك* خبر, بعطيك* خبر, أرد عليك*, هرد عليك*, سأرد عليك*, برد عليك*, نقولك*
conf: أأكد, أؤكد, سأؤكد, هأكد, بأكد, هقرر, بقرر, سأقرر, أقرر, نقرر
when: بعدين, لاحقا, تاني, ثاني, مرة تانية, مرة ثانية, مرة أخرى, بعد شوي, بعد شوية, كمان شوي, بعد كده, بعد كام يوم, بعد كم يوم, قريب
day: بكرة, بكرا, بكره, غدا, الليلة, بالليل, المسا, المساء, مساء, العشية, الأسبوع الجاي, الأسبوع القادم, يومين
not: ما, مش, لم, لا, مو, لسه, لسا, مانيش, ماشي
sure: حسمت, قررت, قررنا, أقدر أأكد, أقدر أوعدك*, أقدر أؤكد, أستطيع التأكيد, أستطيع أن أؤكد, متأكد إذا, متأكدة إذا, متأكد لسه, متأكدة لسه, محسوم, مؤكد, نهائي, أضمن, أوعدك*, عارف إذا, عارفة إذا, عارف لسه, عارفة لسه, هقدر أأكد
mull: أفكر, نفكر, بفكر, هفكر, سأفكر, أفكر فيها, محتار, محتارة, متردد, مترددة, آخد وقتي
park: خليها معلقة, خليه معلق, معلق, معلقة, مش نهائي, مو نهائي, لا تثبت*, ما تثبت*, ما تأكد*, متأكدش, متأكديش, لا تأكد*, سيبها دلوقتي, سيبه دلوقتي, خليها لبعدين, خليه لبعدين, نأجل القرار
there: أوصل, وصلت, اوصل, نوصل, أتأخر, اتأخر, هتأخر, الباب, قدام, تحت, قريب منكم, برا
ask: ابعتلي, ابعتولي, ابعتي لي, أرسل لي, أرسلوا لي, ارسلي, كلمني, كلموني, اتصل بي, اتصلوا بي, قولي لي, خبرني, خبروني, ممكن ترسل*, ممكن تبعت*"),
    ("fa", "ring: زنگ می‌زنم, زنگ میزنم, زنگ بزنم, زنگ خواهم زد, تماس می‌گیرم, تماس میگیرم, تماس بگیرم, تماس خواهم گرفت, پیام می‌دم, پیام میدم, پیام می‌دهم
firm: قطعی, قطعیش, تایید کنم, تأیید کنم, تایید, نهایی, جواب, حتمی, مطمئن, خبر بدم, خبر بدهم, بگم میام
tell: بهتون بگم, بهتون میگم, بهتون می‌گم, خبر میدم, خبر می‌دم, خبر می‌دهم, خبرتون می‌کنم, خبرتون میکنم, جواب میدم, جواب می‌دم, جواب می‌دهم, جواب بدم, اطلاع میدم, اطلاع می‌دم, اطلاع می‌دهم, می‌گم بهتون
conf: تایید می‌کنم, تایید میکنم, تأیید می‌کنم, تصمیم می‌گیرم, تصمیم میگیرم, تصمیم بگیرم
when: بعدا, بعداً, دوباره, بعد, دیرتر, یه کم دیگه, چند روز دیگه, باز, سر فرصت
day: فردا, امشب, شب, عصر, هفته بعد, هفته دیگه, آخر هفته, پس‌فردا
not: نه
sure: قطعی
mull: فکر کنم ببینم, فکر کنم بعد, فکرامو بکنم, فکرهامو بکنم, باید فکر کنم, دارم فکر می‌کنم, دارم فکر میکنم, دودلم, مردد
park: قطعی نیست, قطعی نشده, قطعی نکنید, تصمیم نگرفت*, معلوم نیست, نمی‌تونم قول بدم, نمیتونم قول بدم, مطمئن نیستم بتونم, فعلا نگه دارید, فعلا دست نگه دارید, فعلا ننویسید
there: رسیدم, برسم, می‌رسم, دم در, دیر, نزدیک, پایین
ask: بفرستید, بفرستین, برام بفرست*, زنگ بزنید, زنگ بزنین, خبرم کنید, به من بگید"),
    ("ur", "ring: کال کروں, کال کرتا, کال کرتی, کال کر کے, فون کروں, فون کرتا, فون کرتی, فون کر کے, رابطہ کروں, رابطہ کرتا, رابطہ کرتی, میسج کروں
firm: پکا, فائنل, کنفرم, تصدیق, حتمی, یقینی, جواب
tell: بتاؤں, بتاتا, بتاتی, بتاتے, بتا دوں, بتا دیں گے, جواب دوں, جواب دیں گے, اطلاع دوں
conf: کنفرم کروں, کنفرم کرتا, کنفرم کرتی, تصدیق کروں, فیصلہ کروں, فیصلہ کر کے
when: بعد میں, دوبارہ, پھر, پھر سے, تھوڑی دیر, کچھ دن, سوچ کر
day: کل, شام کو, رات کو, آج شام, آج رات, اگلے ہفتے, دو دن
last: 1
not: نہیں, نہ
sure: پکا, کنفرم, طے, فائنل, فیصلہ, حتمی, یقینی
mull: سوچ کر, سوچنا پڑے گا, سوچنے, سوچ رہا, سوچ رہی, سوچ رہے, سوچ لوں, مشورہ کر کے
park: ابھی رہنے دیں, ابھی رہنے دو, کھلا رہنے دیں, ابھی مت, فی الحال رہنے
there: پہنچ*, دروازے, لیٹ, باہر, نیچے
ask: بھیج دیں, بھیج دیجیے, بھیج دیجئے, مجھے کال, مجھے فون, مجھے بتا"),
    ("ps", "ring: زنګ به ووهم, زنګ وهم, اړیکه به ونیسم, تلیفون به وکړم
firm: پخه, تایید, نهایي, ځواب, ډاډه
tell: خبر به درکړم, ځواب به درکړم, درته به ووایم
conf: تایید به کړم, پرېکړه به وکړم
when: وروسته, بیا
day: سبا, ماښام, بله اونۍ
mull: فکر وکړم, فکر کوم, سوچ وکړم
there: ورسېږم, ناوخته"),
    ("sd", "ring: فون ڪندس, فون ڪري, ڪال ڪندس, رابطو ڪندس
firm: پڪو, فائنل, ڪنفرم, جواب
tell: ٻڌائيندس, ٻڌايان, جواب ڏيندس
conf: ڪنفرم ڪندس, فيصلو ڪندس
when: بعد ۾, ٻيهر, وري
day: سڀاڻي, شام جو, رات جو
mull: سوچي, سوچڻو, سوچيان
there: پهچي, پهچندس, دير"),
    ("he", "ring: אתקשר, אני אתקשר, נתקשר, אצלצל, אחזור אליך, אחזור אלייך, אחזור אליכם, חוזר אליך, חוזרת אליך, חוזר אליכם, חוזרת אליכם, אשלח הודעה, אשלח לך הודעה, אשלח לכם, אדבר איתך, אדבר איתכם
firm: לאשר, אישור, סופית, סופי, בוודאות, תשובה, אם אני מגיע, אם אני מגיעה, אם אני בא, אם אני באה, להגיד בטוח, לסגור
tell: אגיד לך, אגיד לכם, אני אגיד, אודיע, אודיע לך, אודיע לכם, אתן תשובה, אתן לך תשובה, אתן לכם תשובה, אעדכן, אעדכן אותך, אעדכן אתכם, לתת תשובה, אני אעדכן
conf: אאשר, אני אאשר, אחליט, אני אחליט, נחליט, אסגור
when: אחר כך, אחרי זה, מאוחר יותר, יותר מאוחר, שוב, עוד פעם, בהמשך, עוד כמה ימים, תכף, אחרי שאדע, כשאדע
day: מחר, הערב, בערב, בלילה, שבוע הבא, בשבוע הבא, מחרתיים, עד מחר
not: לא, עוד לא, עדיין לא, טרם
sure: החלטתי, סגרתי, סגור, סגור על זה, סגורה על זה, סופי, יודע עדיין, יודעת עדיין, יודע אם, יודעת אם, יודע להגיד, יודעת להגיד, יכול להתחייב, יכולה להתחייב, מתחייב, מתחייבת, מבטיח, מבטיחה, יכול לאשר, יכולה לאשר, בטוח אם, בטוחה אם
mull: לחשוב על זה, אחשוב על זה, חושב על זה, חושבת על זה, אני אחשוב, לחשוב, מתלבט, מתלבטת, להתייעץ
park: פתוח בינתיים, באוויר, תלוי באוויר, בסימן שאלה, אל תסגור, אל תסגרי, אל תסגרו, אל תקבע עדיין, אל תקבעי עדיין, תלוי אם, תלוי ב*
there: כשאגיע, אגיע, מגיע ל*, הגעתי, מאחר, מאחרת, אאחר, הדלת, למטה, בחוץ
ask: תשלח לי, תשלחי לי, תשלחו לי, תתקשר אליי, תתקשרי אליי, תתקשרו אליי, תגיד לי, תגידי לי, תעדכן אותי, תעדכני אותי, תעדכנו אותי, אפשר לשלוח"),
    // ----- South Asia
    ("hi", "ring: फोन कर*, फ़ोन कर*, कॉल कर*, कॉल करके, फिर से फोन, रिंग कर*, मैसेज करूँ*, मैसेज करूं*, संपर्क कर*
firm: फाइनल, फ़ाइनल, पक्का, कन्फर्म, कंफर्म, कन्फ़र्म, पुष्टि, जवाब, निश्चित
tell: बताऊँ*, बताऊं*, बताता, बताती, बताते, बता दूँ*, बता दूं*, बता देंगे, बता पाऊँ*, जवाब दूँ*, जवाब दूं*, जवाब देंगे, जवाब देता, जवाब देती, खबर करूँ*, खबर करूं*
conf: कन्फर्म करूँ*, कन्फर्म करूं*, कंफर्म करूँ*, कंफर्म करूं*, कन्फर्म करता, कन्फर्म करती, फैसला करूँ*, फैसला करूं*, तय करूँ*, तय करूं*, तय करके, डिसाइड कर*
when: बाद में, दोबारा, दुबारा, फिर से, फिर, थोड़ी देर, कुछ दिन, सोच कर, सोचकर, देख कर, देखकर
day: कल, शाम को, रात को, आज शाम, आज रात, अगले हफ्ते, दो दिन में, एक दो दिन
last: 1
not: नहीं, नही, मत
sure: पक्का, कन्फर्म, कंफर्म, कन्फ़र्म, तय, फाइनल, फ़ाइनल, फैसला, फ़ैसला, निश्चित, डिसाइड, श्योर, वादा
mull: सोच कर, सोचकर, सोचना पड़ेगा, सोचना है, सोचने, सोच रहा, सोच रही, सोच रहे, सोच लूँ, सोच लूं, सोचूँगा, सोचूँगी, सोचूंगा, सोचूंगी, मैं देखता हूँ, मैं देखती हूँ, मैं देखता हूं, मैं देखती हूं
park: अभी रहने द*, फिलहाल रहने द*, खुला छोड़*, खुला रहने द*, अधर में, होल्ड पर
there: पहुँच*, पहुंच*, दरवाजे, दरवाज़े, लेट, देर से, बाहर, नीचे
ask: भेज दीजिए, भेज दीजिएगा, भेज दो, भेज देना, भेजिए, मुझे फोन, मुझे कॉल, मुझे बता*, आप बता*"),
    ("hi-latn", "ring: call kar*, phone kar*, fon kar*, ring kar*, message karunga, message karungi, contact kar*
firm: final, pakka, confirm, jawab, sure, kanfarm
tell: bataunga, bataungi, bataoonga, bataoongi, batata, batati, batate, bata dunga, bata dungi, bata denge, bata doonga, bata doongi, jawab dunga, jawab dungi, jawab denge, inform kar*
conf: confirm karunga, confirm karungi, confirm karta, confirm karti, confirm kar dunga, confirm kar dungi, decide kar*, tay kar*, faisla kar*
when: baad mein, baad me, dobara, dubara, phir se, phir, fir se, thodi der, kuch din, soch kar, soch ke, dekh kar, dekh ke
day: kal, shaam ko, sham ko, raat ko, aaj shaam, aaj raat, agle hafte, do din, ek do din
last: 1
not: nahi, nahin, nai, nhi, mat
sure: pakka, confirm, tay, final, faisla, decide, sure, fix, promise, guarantee
mull: soch kar, soch ke, sochna padega, sochna hai, soch raha, soch rahi, soch rahe, soch lu, soch loon, sochunga, sochungi, main dekhti hoon, main dekhta hoon, main dekhti hun, main dekhta hun
park: abhi rehne d*, abhi rahne d*, filhal rehne d*, khula chhod*, khula chod*, khula rehne d*, khula rakh*, hold par, abhi book mat, abhi mat
there: pahunch*, pahuch*, darwaze, late, der se, bahar, neeche, niche
ask: bhej dijiye, bhej dijiyega, bhej dena, bhej do, bhejiye, mujhe call, mujhe phone, mujhe bata*, aap bata*"),
    ("mr", "ring: फोन कर*, कॉल कर*, संपर्क कर*, मेसेज कर*
firm: नक्की, फायनल, फाइनल, कन्फर्म, पक्कं, पक्का, उत्तर, खात्रीने
tell: सांगतो, सांगते, सांगेन, कळवतो, कळवते, कळवेन, सांगू, उत्तर देईन, उत्तर देतो, उत्तर देते
conf: कन्फर्म करतो, कन्फर्म करते, कन्फर्म करेन, ठरवतो, ठरवते, ठरवेन, ठरवून
when: नंतर, पुन्हा, परत, थोड्या वेळाने, काही दिवसांनी, विचार करून
day: उद्या, संध्याकाळी, रात्री, पुढच्या आठवड्यात, दोन दिवसांत
last: 1
not: नाही, नाहीये, नका, नको
sure: नक्की, कन्फर्म, ठरलं, ठरवलं, ठरवले, फायनल, फिक्स
mull: विचार करतो, विचार करते, विचार करून, विचार करायचा, विचार करू
park: आत्ता राहू द*, सध्या राहू द*, खुलं ठेव*, उघडं ठेव*
there: पोहोच*, पोचल*, उशीर, दारात, बाहेर, खाली
ask: पाठवा, पाठव, मला फोन, मला कॉल, मला सांगा, मला कळवा"),
    ("ne", "ring: फोन गर्छु, फोन गरेर, कल गर्छु, कल गरेर, फोन गर्नेछु, सम्पर्क गर्छु
firm: पक्का, फाइनल, कन्फर्म, निश्चित, जवाफ
tell: भन्छु, भन्नेछु, भनौंला, बताउँछु, जवाफ दिन्छु, खबर गर्छु
conf: कन्फर्म गर्छु, निर्णय गर्छु, निर्णय गरेर
when: पछि, फेरि, केही दिन, सोचेर
day: भोलि, बेलुका, साँझ, राति, अर्को हप्ता
last: 1
not: छैन, भएन, गरेको छैन, नगर्नुस्
sure: पक्का, कन्फर्म, निश्चित, फाइनल, निर्णय, टुंगो
mull: सोचेर, सोच्छु, सोच्नु पर्छ, सोच्नुपर्छ, सोचिरहेको, विचार गर्छु, विचार गरेर
park: अहिले नराख्नुस्, खुला राख्नुस्, खुला राखौं
there: पुगेर, पुगेपछि, पुग्छु, ढिलो, ढोका, बाहिर
ask: पठाउनुस्, पठाइदिनुस्, मलाई फोन, मलाई भन्नुस्"),
    ("bn", "ring: ফোন কর*, ফোন দেব, ফোন দিব, ফোন দেবো, কল কর*, কল দেব, কল দিব, যোগাযোগ কর*
firm: ফাইনাল*, পাকা, কনফার্ম, নিশ্চিত, চূড়ান্ত, উত্তর, শিওর
tell: বলব, বলবো, বলছি, জানাব, জানাবো, জানিয়ে দেব, জানিয়ে দেবো, উত্তর দেব, উত্তর দেবো
conf: কনফার্ম করব, কনফার্ম করবো, কনফার্ম করছি, ঠিক করব, সিদ্ধান্ত নেব, সিদ্ধান্ত নেবো, সিদ্ধান্ত নিয়ে
when: পরে, আবার, একটু পরে, কিছুদিন পর, কয়েক দিন, ভেবে
day: কাল, কালকে, রাতে, সন্ধ্যায়, বিকেলে, সামনের সপ্তাহে, আগামীকাল, দুই দিন
last: 1
not: না, নেই, নি, নয়, হয়নি, পারছি না
sure: কনফার্ম, নিশ্চিত, ফাইনাল, পাকা, শিওর, সিদ্ধান্ত, চূড়ান্ত
mull: ভেবে দেখি, ভেবে দেখব, ভেবে দেখবো, ভেবে দেখতে, ভাবতে হবে, ভাবছি, ভেবে জানাব, চিন্তা করে, চিন্তা করছি, চিন্তা করব
park: এখন থাক, আপাতত থাক, খোলা রাখুন, খোলা থাক, ঝুলিয়ে রাখুন
there: পৌঁছে, পৌঁছাই, পৌঁছালে, পৌঁছব, দেরি, দরজা, নিচে, বাইরে
ask: পাঠিয়ে দেবেন, পাঠিয়ে দিন, পাঠাবেন, পাঠান, আমাকে ফোন, আমাকে জানাবেন, আমাকে জানান"),
    ("pa", "ring: ਫ਼ੋਨ ਕਰ*, ਫੋਨ ਕਰ*, ਕਾਲ ਕਰ*
firm: ਪੱਕਾ, ਫਾਈਨਲ, ਕਨਫਰਮ, ਜਵਾਬ
tell: ਦੱਸਾਂਗਾ, ਦੱਸਾਂਗੀ, ਦੱਸਾਂਗੇ, ਦੱਸਦਾ, ਦੱਸਦੀ, ਦੱਸ ਦਿਆਂਗਾ, ਦੱਸ ਦਿਆਂਗੀ, ਜਵਾਬ ਦਿਆਂਗਾ, ਜਵਾਬ ਦਿਆਂਗੀ
conf: ਕਨਫਰਮ ਕਰਾਂਗਾ, ਕਨਫਰਮ ਕਰਾਂਗੀ, ਫ਼ੈਸਲਾ ਕਰ*, ਫੈਸਲਾ ਕਰ*
when: ਬਾਅਦ ਵਿੱਚ, ਦੁਬਾਰਾ, ਫਿਰ, ਫੇਰ
day: ਕੱਲ੍ਹ, ਕੱਲ, ਸ਼ਾਮ ਨੂੰ, ਰਾਤ ਨੂੰ, ਅਗਲੇ ਹਫ਼ਤੇ
last: 1
not: ਨਹੀਂ, ਨਾ
sure: ਪੱਕਾ, ਕਨਫਰਮ, ਫਾਈਨਲ, ਫ਼ੈਸਲਾ, ਫੈਸਲਾ
mull: ਸੋਚ ਕੇ, ਸੋਚਣਾ, ਸੋਚ ਰਿਹਾ, ਸੋਚ ਰਹੀ, ਸੋਚਾਂਗਾ, ਸੋਚਾਂਗੀ
park: ਹਾਲੇ ਰਹਿਣ ਦਿਓ, ਅਜੇ ਰਹਿਣ ਦਿਓ
there: ਪਹੁੰਚ*, ਲੇਟ, ਬਾਹਰ, ਦਰਵਾਜ਼ੇ
ask: ਭੇਜ ਦਿਓ, ਭੇਜ ਦੇਣਾ, ਮੈਨੂੰ ਫੋਨ, ਮੈਨੂੰ ਦੱਸ*"),
    ("gu", "ring: ફોન કર*, કોલ કર*
firm: પાકું, ફાઇનલ, કન્ફર્મ, નક્કી, જવાબ
tell: કહીશ, કહું, જણાવીશ, જણાવું, જવાબ આપીશ
conf: કન્ફર્મ કરીશ, કન્ફર્મ કરું, નક્કી કરીશ, નક્કી કરીને
when: પછી, ફરી, ફરીથી, થોડી વાર, વિચારીને
day: કાલે, સાંજે, રાત્રે, આવતા અઠવાડિયે
last: 1
not: નથી, નહીં, નહિ
sure: પાકું, કન્ફર્મ, નક્કી, ફાઇનલ
mull: વિચારીને, વિચારવું, વિચારીશ, વિચારું, વિચારી રહ્યો, વિચારી રહી
park: હમણાં રહેવા દો, અત્યારે રહેવા દો
there: પહોંચ*, મોડું, બહાર, દરવાજે
ask: મોકલી આપ*, મોકલજો, મને ફોન, મને જણાવ*"),
    ("or", "ring: ଫୋନ କରିବି, ଫୋନ କରି, କଲ କରିବି, କଲ କରି
firm: ପକ୍କା, ଫାଇନାଲ, କନଫର୍ମ, ନିଶ୍ଚିତ, ଉତ୍ତର
tell: କହିବି, ଜଣାଇବି, ଉତ୍ତର ଦେବି
conf: କନଫର୍ମ କରିବି, ସ୍ଥିର କରିବି
when: ପରେ, ପୁଣି, ଆଉଥରେ
day: କାଲି, ସନ୍ଧ୍ୟାରେ, ରାତିରେ
last: 1
not: ନାହିଁ, ନୁହେଁ
sure: ପକ୍କା, କନଫର୍ମ, ନିଶ୍ଚିତ, ଫାଇନାଲ
mull: ଭାବି, ଭାବିବି, ଭାବୁଛି
there: ପହଞ୍ଚ*, ଡେରି
ask: ପଠାଇ ଦିଅନ୍ତୁ, ମୋତେ ଫୋନ"),
    ("ta", "ring: போன் பண்ணி, போன் பண்றேன், போன் பண்ணுறேன், போன் செய்து, போன் செய்கிறேன், கால் பண்ணி, கால் பண்றேன், கால் பண்ணுறேன், கூப்பிடுறேன், கூப்பிட்டு, அழைக்கிறேன், அழைத்து, தொடர்பு கொள்கிறேன்
firm: உறுதியா, உறுதியாக, உறுதி, கன்ஃபார்ம், கன்பார்ம், ஃபைனல், பைனல், கண்டிப்பா சொல்*, முடிவு, முடிவா, பதில்
tell: சொல்றேன், சொல்லுறேன், சொல்கிறேன், சொல்லிடறேன், தெரிவிக்கிறேன், பதில் சொல்*
conf: கன்ஃபார்ம் பண்றேன், கன்பார்ம் பண்றேன், உறுதி பண்றேன், உறுதி செய்கிறேன், முடிவு பண்ணி, முடிவு பண்றேன், முடிவு செய்து
when: அப்புறம், அப்புறமா, பிறகு, மறுபடியும், மறுபடி, திரும்ப, திரும்பவும், மீண்டும், கொஞ்சம் கழிச்சு, யோசிச்சு, யோசித்து
day: நாளைக்கு, நாளை, சாயங்காலம், மாலையில், ராத்திரி, இரவு, அடுத்த வாரம், ரெண்டு நாள்ல
last: 1
not: இல்ல, இல்லை, வேண்டாம், பண்ணல, முடியல
sure: உறுதியா, உறுதியாக, கன்ஃபார்ம், கன்பார்ம், முடிவு, ஃபைனல்
mull: யோசிச்சு, யோசித்து, யோசிக்கணும், யோசிக்க வேண்டும், யோசிக்கிறேன், யோசிச்சிட்டு
park: இப்போதைக்கு விடுங்க, இப்போதைக்கு வேண்டாம், அப்படியே விடுங்க
there: வந்ததும், வந்துட்டு, வந்தவுடன், லேட், வாசல், வெளிய, கீழ
ask: அனுப்புங்க, அனுப்புங்கள், அனுப்பிடுங்க, எனக்கு போன், எனக்கு கால், எனக்கு சொல்லுங்க"),
    ("te", "ring: ఫోన్ చేసి, ఫోన్ చేస్తాను, ఫోన్ చేస్తా, కాల్ చేసి, కాల్ చేస్తాను, కాల్ చేస్తా
firm: ఖచ్చితంగా, కచ్చితంగా, కన్ఫర్మ్, ఫైనల్, పక్కా, సమాధానం, నిర్ణయం
tell: చెప్తాను, చెప్తా, చెబుతాను, చెబుతా, తెలియజేస్తాను, సమాధానం ఇస్తాను
conf: కన్ఫర్మ్ చేస్తాను, కన్ఫర్మ్ చేస్తా, నిర్ణయించుకుని, నిర్ణయించుకుంటాను, డిసైడ్ చేసి
when: తర్వాత, మళ్ళీ, మళ్లీ, కొంచెం సేపు, ఆలోచించి
day: రేపు, సాయంత్రం, రాత్రి, వచ్చే వారం
last: 1
not: లేదు, కాదు, కాలేదు, చేయలేదు, వద్దు
sure: కన్ఫర్మ్, ఖచ్చితంగా, కచ్చితంగా, ఫైనల్, పక్కా, నిర్ణయం
mull: ఆలోచించి, ఆలోచించాలి, ఆలోచిస్తాను, ఆలోచిస్తా, ఆలోచిస్తున్నా*
park: ఇప్పటికి వదిలేయండి, ప్రస్తుతానికి వద్దు
there: వచ్చాక, వచ్చిన తర్వాత, చేరుకున్నాక, లేట్, ఆలస్యం, బయట
ask: పంపండి, పంపించండి, నాకు ఫోన్, నాకు కాల్, నాకు చెప్పండి"),
    ("kn", "ring: ಫೋನ್ ಮಾಡಿ, ಫೋನ್ ಮಾಡ್ತೀನಿ, ಫೋನ್ ಮಾಡುತ್ತೇನೆ, ಕಾಲ್ ಮಾಡಿ, ಕಾಲ್ ಮಾಡ್ತೀನಿ, ಕರೆ ಮಾಡಿ, ಕರೆ ಮಾಡುತ್ತೇನೆ
firm: ಖಚಿತವಾಗಿ, ಖಚಿತ, ಕನ್ಫರ್ಮ್, ಫೈನಲ್, ಪಕ್ಕಾ, ಉತ್ತರ
tell: ಹೇಳ್ತೀನಿ, ಹೇಳುತ್ತೇನೆ, ತಿಳಿಸುತ್ತೇನೆ, ತಿಳಿಸ್ತೀನಿ, ಉತ್ತರ ಕೊಡ್ತೀನಿ
conf: ಕನ್ಫರ್ಮ್ ಮಾಡ್ತೀನಿ, ಕನ್ಫರ್ಮ್ ಮಾಡುತ್ತೇನೆ, ನಿರ್ಧಾರ ಮಾಡಿ, ನಿರ್ಧರಿಸಿ
when: ಆಮೇಲೆ, ನಂತರ, ಮತ್ತೆ, ಸ್ವಲ್ಪ ಹೊತ್ತು, ಯೋಚಿಸಿ
day: ನಾಳೆ, ಸಂಜೆ, ರಾತ್ರಿ, ಮುಂದಿನ ವಾರ
last: 1
not: ಇಲ್ಲ, ಆಗಿಲ್ಲ, ಮಾಡಿಲ್ಲ, ಬೇಡ
sure: ಖಚಿತ, ಕನ್ಫರ್ಮ್, ಫೈನಲ್, ಪಕ್ಕಾ, ನಿರ್ಧಾರ
mull: ಯೋಚನೆ ಮಾಡಿ, ಯೋಚನೆ ಮಾಡ್ತೀನಿ, ಯೋಚಿಸಿ, ಯೋಚಿಸಬೇಕು, ಯೋಚಿಸ್ತೀನಿ, ಯೋಚಿಸುತ್ತೇನೆ
park: ಸದ್ಯಕ್ಕೆ ಬಿಡಿ, ಈಗ ಬೇಡ
there: ಬಂದಾಗ, ಬಂದ ಮೇಲೆ, ತಲುಪಿ*, ಲೇಟ್, ತಡ, ಹೊರಗೆ
ask: ಕಳುಹಿಸಿ, ಕಳಿಸಿ, ನನಗೆ ಫೋನ್, ನನಗೆ ಕಾಲ್, ನನಗೆ ಹೇಳಿ"),
    ("ml", "ring: വിളിക്കാം, വിളിച്ച്, വിളിച്ചിട്ട്, ഫോൺ ചെയ്യാം, ഫോൺ ചെയ്ത്, കോൾ ചെയ്യാം
firm: ഉറപ്പായി, ഉറപ്പായിട്ട്, ഉറപ്പ്, കൺഫേം, ഫൈനൽ, മറുപടി, തീരുമാനം
tell: പറയാം, അറിയിക്കാം, മറുപടി തരാം
conf: കൺഫേം ചെയ്യാം, ഉറപ്പിക്കാം, തീരുമാനിക്കാം, തീരുമാനിച്ചിട്ട്
when: പിന്നെ, പിന്നീട്, വീണ്ടും, കുറച്ച് കഴിഞ്ഞ്, ആലോചിച്ച്
day: നാളെ, വൈകുന്നേരം, വൈകിട്ട്, രാത്രി, അടുത്ത ആഴ്ച
last: 1
not: ഇല്ല, അല്ല, ആയിട്ടില്ല, ചെയ്തിട്ടില്ല, വേണ്ട
sure: ഉറപ്പ്, ഉറപ്പായി, കൺഫേം, ഫൈനൽ, തീരുമാനം
mull: ആലോചിച്ച്, ആലോചിച്ചിട്ട്, ആലോചിക്കണം, ആലോചിക്കാം, ആലോചിക്കട്ടെ, ആലോചിക്കുക*
park: തൽക്കാലം വേണ്ട, ഇപ്പോൾ വേണ്ട
there: എത്തിയ*, എത്തുമ്പോൾ, വൈകി, വൈകും, പുറത്ത്
ask: അയക്കൂ, അയച്ചു തര*, അയക്കണം, എന്നെ വിളിക്ക*, എന്നോട് പറയ*"),
    ("si", "ring: කෝල් කරලා, කෝල් කරන්නම්*, කෝල් එකක් දෙන්නම්*, කතා කරලා, කතා කරන්නම්*, ෆෝන් කරලා, ෆෝන් කරන්නම්*, ඇමතුමක්, මැසේජ් එකක් දාන්නම්*
firm: හරියටම, ස්ථිරවම, ස්ථිර, ෂුවර් එකටම, ෂුවර්, කන්ෆර්ම්, තහවුරු, උත්තරයක්, උත්තරේ, තීරණේ, තීරණයක්, එනවද
tell: කියන්නම්*, කියන්නං*, දැනුම් දෙන්නම්*, දන්වන්නම්*, උත්තරයක් දෙන්නම්*, කියලා දෙන්නම්*
conf: කන්ෆර්ම් කරන්නම්*, තහවුරු කරන්නම්*, තීරණය කරන්නම්*, තීරණය කරලා
when: පස්සේ, පස්සෙ, ආයෙ, ආයේ, ආයෙත්, නැවත, ටිකකින්, ටිකක් ඉඳලා, දවස් දෙකකින්, හිතලා, බලලා
day: හෙට, හවසට, හවස, රෑට, අද රෑ, ලබන සතියේ
last: 1
not: නැහැ, නෑ, නැති, බැහැ, බෑ, එපා
sure: ෂුවර්, ස්ථිර, කන්ෆර්ම්, තීරණය, තහවුරු, හරියටම කියන්න
mull: හිතලා, හිතන්න ඕන, හිතලා බලලා, හිතලා බලන්නම්*, කල්පනා කරලා, කල්පනා කරන්න, හිතනවා තාම
park: දැනට තියන්න, දැනට එහෙම තියන්න, තාම දාන්න එපා, දැනට දාන්න එපා
there: ආවම, ආවාම, ළඟට, පරක්කු, දොර, පල්ලෙහා, එළියේ
ask: එවන්න, එවනවද, මට කෝල්, මට කියන්න, මට කතා"),
    // ----- Cyrillic
    ("ru", "ring: перезвоню, позвоню, наберу, звякну, созвонимся, свяжусь, напишу, отпишусь, отзвонюсь, вернусь к вам, позвонить, перезвонить
firm: подтвердить, подтверждение, подтверждаю, подтвержу, точно сказать, скажу точно, окончательно, окончательный, наверняка, точный ответ, ответ, чтобы сказать, сказать буду ли, определенно, смогу ли, приду ли
tell: скажу, сообщу, отвечу, дам ответ, дам знать, дам точный, уведомлю, предупрежу
conf: подтвержу, решу, решим, определюсь, определимся
when: позже, попозже, потом, еще раз, снова, чуть позже, ближе к делу, ближе к дате, через пару дней, через несколько дней, как узнаю, когда узнаю, когда определюсь, на днях
day: завтра, вечером, сегодня вечером, послезавтра, на следующей неделе, в выходные, ночью, к вечеру
not: не, пока не, ничего не, еще не, нет
sure: решил, решила, решили, определился, определилась, обещаю, гарантирую, могу подтвердить, готов подтвердить, готова подтвердить, могу сказать, могу точно, окончательно, подтверждено, подтверждаю, уверен смогу, уверена смогу, уверен что смогу, уверена что смогу, знаю смогу, знаю точно, знаю получится, факт что, считайте это
mull: подумать, подумаю, подумаем, обдумаю, обдумать, поразмыслить, думаю еще, сомневаюсь, колеблюсь, взвесить
park: в подвешенном, под вопросом, пока оставим так, пока оставьте так, пока ничего не записывайте, пока без брони, пока не фиксируйте, не бронируйте пока, вилами по воде, пока отложим, карандашом
there: приеду, приду к, подъеду, подойду, доеду, опоздаю, опаздываю, задержусь, у входа, у двери, на месте, внизу
ask: пришлите, отправьте, скиньте, перезвоните, позвоните мне, напишите, напомните, дайте мне знать, сообщите"),
    ("uk", "ring: передзвоню, зателефоную, подзвоню, наберу, зв'яжуся, звяжуся, напишу, відпишу, зателефонувати, передзвонити, подзвонити
firm: підтвердити, підтвердження, підтверджую, підтверджу, напевно, остаточно, остаточну, остаточна, точно сказати, скажу точно, відповідь, чи зможу, чи прийду, чи буду, щоб сказати
tell: скажу, повідомлю, відповім, дам відповідь, дам знати, попереджу
conf: підтверджу, вирішу, вирішимо, визначуся, визначусь
when: пізніше, трохи пізніше, потім, ще раз, ще, знову, ближче до дати, за кілька днів, за пару днів, як дізнаюся, коли дізнаюся, згодом, днями
day: завтра, ввечері, увечері, сьогодні ввечері, післязавтра, наступного тижня, на вихідних, вночі
not: не, ще не, поки не, нічого не, ні
sure: вирішив, вирішила, вирішили, визначився, визначилася, визначилась, обіцяю, гарантую, можу підтвердити, можу сказати, можу точно, остаточно, підтверджено, впевнений що зможу, впевнена що зможу, знаю чи, знаю точно
mull: подумати, подумаю, подумаємо, обміркую, обміркувати, вагаюся, вагаюсь, зважити, поміркую, поміркувати
park: під питанням, у підвішеному, в підвішеному, поки залишимо так, поки залиште так, поки нічого не записуйте, поки не фіксуйте, відкладемо
there: приїду, прийду до, під'їду, підїду, підійду, доїду, запізнюся, запізнюсь, спізнюся, біля входу, біля дверей, на місці, внизу
ask: надішліть, пришліть, скиньте, перетелефонуйте, зателефонуйте мені, напишіть, нагадайте, повідомте"),
    ("be", "ring: перазваню, патэлефаную, пазваню, набяру, напішу, звяжуся
firm: пацвердзіць, пацвярджэнне, пацверджу, канчаткова, дакладна сказаць, адказ, напэўна сказаць
tell: скажу, паведамлю, адкажу, дам ведаць, дам адказ
conf: пацверджу, вырашу
when: пазней, потым, яшчэ раз, зноў, праз пару дзён
day: заўтра, увечары, вечарам, на наступным тыдні
not: не, яшчэ не, пакуль не
sure: вырашыў, вырашыла, абяцаю, гарантую, магу пацвердзіць, магу дакладна, канчаткова
mull: падумаць, падумаю, абдумаць, вагаюся
park: пад пытаннем, пакуль пакінем так
there: прыеду, падыду, спазнюся, на месцы
ask: дашліце, прышліце, патэлефануйце мне"),
    ("bg", "ring: ще се обадя, ще звънна, ще ви се обадя, ще ви звънна, ще се чуем, ще пиша, ще ви пиша, да се обадя, да ви се обадя, пак ще се обадя, обаждам се пак
firm: потвърдя, да потвърдя, потвърждение, окончателно, окончателен, със сигурност, отговор, дали ще, за да кажа, да ви кажа
tell: ще ви кажа, ще ти кажа, ще кажа, ще ви уведомя, ще ви отговоря, ще дам отговор, ще ви дам отговор, ще съобщя, ще ви съобщя
conf: ще потвърдя, ще реша, ще решим
when: по късно, после, пак, отново, след няколко дни, след малко, като разбера, когато разбера
day: утре, довечера, вечерта, другата седмица, следващата седмица
not: не, още не, все още не
sure: решил, решила, обещавам, гарантирам, потвърждавам, потвърдено, мога да потвърдя, мога да кажа, окончателно, знам дали, знам със сигурност
mull: помисля, да помисля, ще помисля, да си помисля, обмисля, колебая се
park: под въпрос, на изчакване, засега го оставете, засега да остане, не ме записвайте още
there: пристигна, стигна, закъснея, пред вратата, отпред, долу
ask: изпратете ми, пратете ми, обадете ми се, напишете ми"),
    ("mk", "ring: ќе се јавам, ќе ви се јавам, ќе ѕвонам, ќе ви ѕвонам, ќе пишам, да се јавам
firm: потврдам, да потврдам, потврда, конечно, конечен, сигурно, одговор, дали ќе
tell: ќе ви кажам, ќе кажам, ќе ви јавам, ќе дадам одговор, ќе ви одговорам
conf: ќе потврдам, ќе одлучам
when: подоцна, после, пак, повторно, за неколку дена
day: утре, вечерва, навечер, следната недела
not: не, уште не, сè уште не
sure: одлучил, одлучила, ветувам, гарантирам, потврдено, можам да потврдам, можам да кажам, знам дали
mull: размислам, да размислам, ќе размислам, да си помислам
park: под знак прашање, на чекање
there: стигнам, пристигнам, задоцнам, пред врата
ask: испратете ми, пратете ми, јавете ми се"),
    ("sr", "ring: зваћу, позваћу, назваћу, јавићу се, јавићу вам се, јавим се, позвати, назвати, писаћу, чујемо се, да се јавим, зовем вас, зовем опет
firm: потврдим, да потврдим, потврда, потврду, потврдити, коначно, коначан, сигурно да кажем, сигурно кажем, одговор, да ли могу, да ли долазим
tell: рећи ћу, казаћу, да вам кажем, јавићу, даћу одговор, даћу вам одговор, обавестићу, одговорићу
conf: потврдићу, одлучићу, ћу потврдити, ћу одлучити, одлучим
when: касније, после, поново, опет, још једном, за пар дана, за који дан, кад будем знао, кад будем знала
day: сутра, вечерас, увече, следеће недеље, идуће недеље
not: не, нисам, није, још не, још нисам, нећу
sure: одлучио, одлучила, решио, решила, обећавам, гарантујем, потврђено, могу да потврдим, могу да кажем, могу да обећам, знам да ли, коначно
mull: размислим, да размислим, размислићу, размишљам, двоумим се, промислим
park: под знаком питања, на чекању, нека остане отворено, немојте још да, немојте још
there: стигнем, дођем до, закасним, касним, испред, врата, доле
ask: пошаљите ми, пошаљи ми, јавите ми, позовите ме"),
    ("kk", "ring: қайта қоңырау шаламын, қоңырау шаламын, қоңырау шалып, хабарласамын, хабарласып, телефон соғамын, звандаймын
firm: растау, растаймын, нақты, анық, түпкілікті, жауап
tell: айтамын, жауап беремін, хабар беремін, хабарлаймын
conf: растаймын, шешемін, шешіп
when: кейін, кейінірек, қайта, тағы, бірнеше күннен кейін, ойланып
day: ертең, кешке, келесі аптада
last: 1
not: емес, жоқ, жоқпын
sure: нақты, анық, шешілген, шешкен
mull: ойланып, ойланайын, ойланамын, ойлануым керек, ойланып көрейін
park: әзірге қоя тұрыңыз
there: жеткенде, жеткен соң, кешік*, есік
ask: жіберіңіз, жіберіңізші, маған айтыңыз"),
    ("mn", "ring: эргэж залгана, эргээд залгана, залгана, залгаад, залгая, утасдана, утасдаад, холбогдоно, эргэж холбогдоно
firm: баталгаажуулах, баталгаажуулна, тодорхой, баттай, эцсийн, хариу
tell: хэлнэ, хэлье, хэлэхээр, мэдэгдэнэ, хариу өгнө, хариуг нь
conf: баталгаажуулна, шийднэ, шийдээд
when: дараа, дараа нь, дахин, дахиад, эргээд, хэд хоногийн дараа, бодож байгаад
day: маргааш, орой, өнөө орой, дараа долоо хоногт
last: 1
not: үгүй, биш
sure: тодорхой, баттай, баталгаатай
mull: бодож байгаад, бодож үзье, бодож үзээд, бодъё, бодох хэрэгтэй
park: одоохондоо түр
there: очоод, ирээд, хоцор*, үүд
ask: явуулаарай, илгээгээрэй, надад хэлээрэй"),
    // ----- Greek, Georgian, Armenian, Ethiopic
    ("el", "ring: ξαναπάρω, θα σας πάρω, θα σε πάρω, σας ξαναπαίρνω, σας παίρνω, σε παίρνω, θα πάρω τηλέφωνο, θα τηλεφωνήσω, θα σας τηλεφωνήσω, θα σας καλέσω, ξανακαλέσω, θα επικοινωνήσω, θα στείλω μήνυμα, θα σας στείλω
firm: επιβεβαιώσω, επιβεβαίωση, σίγουρα, οριστικά, οριστική, απάντηση, σας πω αν, σου πω αν, να σας πω, αν θα, αν μπορώ, στα σίγουρα
tell: σας πω, σου πω, θα πω, σας ενημερώσω, σε ενημερώσω, σας απαντήσω, δώσω απάντηση, σας λέω, σας ειδοποιήσω
conf: επιβεβαιώσω, αποφασίσω, αποφασίσουμε, θα δω
when: αργότερα, μετά, ξανά, πάλι, σε λίγο, σε λίγες μέρες, όταν ξέρω, μόλις ξέρω, κάποια άλλη στιγμή
day: αύριο, το βράδυ, απόψε, το απόγευμα, την άλλη εβδομάδα, την επόμενη εβδομάδα, μεθαύριο
not: δεν, δε, όχι, μην, τίποτα
sure: αποφάσισα, αποφασίσει, σίγουρος αν, σίγουρη αν, σίγουρος ακόμα, σίγουρη ακόμα, σίγουρο ακόμα, υπόσχομαι, εγγυώμαι, επιβεβαιώσω, οριστικό, ξέρω αν, ξέρω ακόμα, δεσμευτώ, δεσμεύομαι, κλεισμένο
mull: το σκεφτώ, να σκεφτώ, σκεφτώ λίγο, το σκέφτομαι, σκέφτομαι ακόμα, διστάζω
park: σε εκκρεμότητα, σε αναμονή, στον αέρα, αφήστε το προς το παρόν, ας το αφήσουμε, με επιφύλαξη
there: φτάσω, φτάνω, έρθω, αργήσω, πόρτα, απ έξω, κάτω, κοντά
ask: στείλτε μου, στείλε μου, μου στείλετε, πάρτε με, πείτε μου, ενημερώστε με, μου στέλνετε"),
    ("ka", "ring: გადმოგირეკავთ, დაგირეკავთ, დავრეკავ, გადმოვრეკავ, დაგიკავშირდებით, მოგწერთ, დარეკვა
firm: დავადასტურო, დადასტურება, დაგიდასტურებთ, ზუსტად, საბოლოოდ, საბოლოო, პასუხი, პასუხს
tell: გეტყვით, გეტყვი, შეგატყობინებთ, გიპასუხებთ, მოგახსენებთ, პასუხს გაგცემთ
conf: დავადასტურებ, დაგიდასტურებთ, გადავწყვეტ, გადავწყვეტთ
when: მოგვიანებით, მერე, შემდეგ, ისევ, კიდევ ერთხელ, ხელახლა, რამდენიმე დღეში
day: ხვალ, საღამოს, დღეს საღამოს, შემდეგ კვირას, ზეგ
not: არ, ვერ, ჯერ არ, ჯერ ვერ, არა
sure: გადამიწყვეტია, გადავწყვიტე, დაზუსტებული, დადასტურებული, დაგპირდებით, გეტყვით ზუსტად, ვადასტურებ
mull: დავფიქრდები, დაფიქრება, დავფიქრდე, მოვიფიქრებ, მოვიფიქრო, ვფიქრობ ჯერ
park: ჯერჯერობით დატოვეთ, ღიად დავტოვოთ, ღიად დატოვეთ
there: მოვალ, მივალ, დავაგვიანებ, კართან, რომ მოვალ
ask: გამომიგზავნეთ, მომწერეთ, დამირეკეთ, მითხარით"),
    ("hy", "ring: կզանգեմ, կզանգահարեմ, հետ կզանգեմ, կապ կհաստատեմ, կկապվեմ, կգրեմ, զանգեմ
firm: հաստատել, հաստատեմ, հաստատում, վերջնական, վերջնականապես, ստույգ, պատասխան, հաստատ ասեմ
tell: կասեմ, կտեղեկացնեմ, կպատասխանեմ, պատասխան կտամ
conf: կհաստատեմ, կորոշեմ, կորոշենք
when: հետո, ավելի ուշ, նորից, էլի, մեկ էլ, մի քանի օրից, կրկին
day: վաղը, երեկոյան, այս երեկո, հաջորդ շաբաթ
not: չեմ, չի, դեռ չեմ, դեռ
sure: որոշել, կարող հաստատել, կարող ասել, հաստատ չէ, հաստատված, խոստանում, հստակ
mull: մտածեմ, կմտածեմ, մտածել, պիտի մտածեմ, տատանվում
park: բաց թողեք, բաց թողնենք, առայժմ թողեք
there: հասնեմ, կհասնեմ, ուշանամ, կուշանամ, դռան
ask: ուղարկեք, զանգեք ինձ, ասեք ինձ"),
    ("am", "ring: እደውላለሁ, እደውልልዎታለሁ, እደውላለው, ደውዬ, መልሼ እደውላለሁ
firm: ለማረጋገጥ, አረጋግጣለሁ, በእርግጠኝነት, የመጨረሻ, መልስ, መልሱን
tell: እነግርዎታለሁ, እነግራችኋለሁ, እነግርሃለሁ, አሳውቃለሁ, አሳውቅዎታለሁ, መልስ እሰጣለሁ
conf: አረጋግጣለሁ, እወስናለሁ, ወስኜ
when: በኋላ, እንደገና, ደግሜ, ቆይቼ, ከጥቂት ቀናት በኋላ, አስቤበት
day: ነገ, ማታ, ምሽት, በሚቀጥለው ሳምንት
mull: አስቤበት, ላስብበት, አስባለሁ, ማሰብ አለብኝ
there: ስደርስ, ከደረስኩ, ከዘገየሁ
ask: ላኩልኝ, ይላኩልኝ, ደውሉልኝ"),
    // ----- without spaces
    ("th", "ring: โทรมา, โทรกลับ, โทรไป, จะโทร, โทรหา, โทรแจ้ง, ติดต่อกลับ, ติดต่อมา, ติดต่อไป, ทักมา, ทักไป
firm: ยืนยัน, คอนเฟิร์ม, แน่นอน, แน่ๆ, ชัวร์, ตัดสินใจ, คำตอบ, สรุป, ฟันธง, ว่าไปได้ไหม, ว่าจะไป
tell: ให้คำตอบ, แจ้งให้ทราบ, บอกอีก, แจ้งอีก, จะแจ้ง, จะบอก, แจ้งกลับ, บอกได้
conf: ยืนยัน, คอนเฟิร์ม, ตัดสินใจ, สรุป
when: อีกที, อีกรอบ, อีกครั้ง, ทีหลัง, ภายหลัง, ค่อย
day: เย็นนี้, คืนนี้, พรุ่งนี้, ตอนเย็น, ตอนค่ำ, อาทิตย์หน้า, สองสามวัน, สองวัน
not: ยังไม่, ไม่ค่อย, ไม่กล้า
sure: แน่ใจ, แน่นอน, ชัวร์, ตัดสินใจ, ยืนยัน, คอนเฟิร์ม, รับปาก, สรุป, รู้ว่าจะ, รู้เลยว่า
mull: คิดดูก่อน, ขอคิด, ไปคิด, ตัดสินใจก่อน, ลังเล, ขอดูก่อน
park: เอาไว้ก่อน, พักไว้ก่อน, อย่าเพิ่งล็อก, อย่าเพิ่งลง, อย่าเพิ่งยืนยัน, ยังไม่เอา, แขวนไว้ก่อน
there: ถึงแล้ว, ถึงหน้า, ไปถึง, มาถึง, ใกล้ถึง, ไปสาย, มาสาย
ask: รบกวน, ช่วย, ส่งข้อความ, ส่งมา, ส่งให้"),
    ("lo", "ring: ໂທມາ, ໂທກັບ, ຈະໂທ, ໂທຫາ, ຕິດຕໍ່ກັບ
firm: ຢືນຢັນ, ແນ່ນອນ, ຄອນເຟີມ, ຕັດສິນໃຈ, ຄຳຕອບ
tell: ໃຫ້ຄຳຕອບ, ຈະແຈ້ງ, ຈະບອກ, ບອກອີກ, ແຈ້ງອີກ
conf: ຢືນຢັນ, ຕັດສິນໃຈ, ຄອນເຟີມ
when: ອີກທີ, ອີກຄັ້ງ, ອີກເທື່ອ, ພາຍຫຼັງ, ຄ່ອຍ
day: ມື້ອື່ນ, ແລງນີ້, ຄືນນີ້, ອາທິດໜ້າ
not: ຍັງບໍ່, ບໍ່ທັນ
sure: ແນ່ໃຈ, ແນ່ນອນ, ຕັດສິນໃຈ, ຢືນຢັນ
mull: ຂໍຄິດ, ຄິດເບິ່ງ, ໄປຄິດ
there: ຮອດແລ້ວ, ໄປຮອດ, ມາຊ້າ, ໄປຊ້າ
ask: ຊ່ວຍ, ລົບກວນ, ສົ່ງຂໍ້ຄວາມ"),
    ("km", "ring: ទូរស័ព្ទមក, ទូរស័ព្ទទៅ, នឹងទូរស័ព្ទ, តេមក, តេទៅ, នឹងតេ, ទាក់ទងមក, ទាក់ទងទៅ
firm: បញ្ជាក់, ប្រាកដ, ចម្លើយ, សម្រេចចិត្ត, ច្បាស់
tell: ប្រាប់ពេល, នឹងប្រាប់, ចាំប្រាប់, ឆ្លើយតប
conf: បញ្ជាក់, សម្រេចចិត្ត
when: ពេលក្រោយ, ម្តងទៀត, ម្ដងទៀត, ក្រោយមក, ចាំ
day: ស្អែក, ល្ងាចនេះ, យប់នេះ, អាទិត្យក្រោយ
not: មិនទាន់, មិនអាច
sure: ប្រាកដ, សម្រេច, បញ្ជាក់, ច្បាស់
mull: គិតសិន, គិតមើល, សុំគិត, ពិចារណា
there: មកដល់, ទៅដល់, មកយឺត, ទៅយឺត
ask: ផ្ញើសារ, ជួយ, សូមផ្ញើ"),
    ("my", "ring: ဖုန်းပြန်ဆက်, ဖုန်းဆက်, ပြန်ဆက်, ပြန်ခေါ်, ဆက်သွယ်
firm: အတည်ပြု, သေချာ, ကွန်ဖမ်း, ဆုံးဖြတ်, အဖြေ
tell: ပြန်ပြော, ပြောပြ, အကြောင်းပြန်, အဖြေပေး
conf: အတည်ပြု, ဆုံးဖြတ်, ကွန်ဖမ်း
when: နောက်မှ, ပြီးမှ, ထပ်, နောက်တစ်ခါ
day: မနက်ဖြန်, ညနေ, ဒီည, နောက်အပတ်
mull: စဉ်းစား
there: ရောက်ရင်, ရောက်တော့, နောက်ကျ
ask: ပို့ပေး, ပို့ပါ, ပေးပါ"),
    // ----- South East Asia
    ("vi", "ring: gọi lại, gọi điện lại, sẽ gọi, em gọi, tôi gọi, chị gọi, anh gọi, liên hệ lại, nhắn lại, sẽ nhắn, alo lại, điện lại
firm: xác nhận, chốt, chắc chắn, chính thức, câu trả lời, cho chắc, có đi được không, có đến được không, dứt khoát, quyết định
tell: báo lại, báo cho, sẽ báo, em báo, tôi báo, trả lời lại, trả lời sau, trả lời cho, nói lại, thông báo lại
conf: xác nhận, chốt, quyết định, quyết
when: sau, lại, lần nữa, rồi mới, vài hôm nữa, mấy hôm nữa, lát nữa, khi nào biết, tính sau
day: tối nay, mai, ngày mai, chiều nay, tuần sau, vài ngày nữa, mốt
not: chưa, không, chẳng
sure: chắc được, chắc đi được, chốt, quyết, quyết được, hứa, dám hứa, dám chắc, xác nhận được, biết chắc, rõ có
mull: suy nghĩ thêm, nghĩ thêm, nghĩ kỹ, cân nhắc, tính lại, suy nghĩ lại, còn phân vân, đang phân vân, còn lưỡng lự
park: cứ để đó, tạm để đó, khoan đã, đừng ghi vội, chưa ghi vội, giữ tạm, để tạm, treo đó
there: tới nơi, đến nơi, khi nào tới, khi nào đến, trễ, muộn, trước cửa, dưới nhà, gần tới
ask: gửi cho em, gửi cho tôi, gửi em, nhắn cho em, nhắn cho tôi, gọi cho em, gọi cho tôi, báo cho em, báo cho tôi, giúp em, giúp tôi"),
    ("id", "ring: saya telepon, saya telpon, aku telepon, aku telpon, saya hubungi, aku hubungi, menghubungi lagi, telepon lagi, telpon lagi, menelepon lagi, saya wa, aku wa, saya kontak
firm: konfirmasi, mengonfirmasi, kepastian, kepastiannya, memastikan, pasti, jawaban, jawabannya, final, fix, jadi atau tidak, jadi enggaknya, jadi tidaknya
tell: saya kabari, aku kabari, kita kabari, kami kabari, saya kabarin, aku kabarin, saya beri tahu, saya kasih tahu, aku kasih tahu, saya jawab, saya infokan, kasih kabar, beri kabar, kasih jawaban
conf: saya konfirmasi, aku konfirmasi, saya pastikan, saya putuskan, aku putuskan, saya tentukan
when: nanti, lagi, kemudian, belakangan, beberapa hari lagi, lain waktu, kalau sudah tahu
day: besok, malam ini, nanti malam, nanti sore, minggu depan, lusa, dalam dua hari
not: belum, tidak, nggak, enggak, gak, ga
sure: pasti, tentu, memutuskan, putuskan, diputuskan, fix, final, bisa janji, janji, bisa pastikan, bisa memastikan, bisa konfirmasi, yakin bisa, tahu bisa
mull: pikir pikir, pikirkan dulu, pikirin dulu, pertimbangkan, mikir dulu, masih mikir, masih bingung, masih ragu, saya pikirkan
park: tahan dulu, digantung dulu, biarkan dulu, jangan dicatat dulu, jangan dikunci, jangan difix, belum jadi, sementara tahan
there: sampai di, sudah sampai, kalau sampai, tiba, terlambat, telat, depan pintu, di depan, di bawah
ask: kirim*, tolong, hubungi saya, telepon saya, kabari saya, kabari aku, beri tahu saya"),
    ("ms", "ring: saya call, saya telefon, saya hubungi, call balik, telefon balik, telefon semula, hubungi semula, saya whatsapp, saya mesej
firm: sahkan, mengesahkan, pengesahan, kepastian, muktamad, pasti, jawapan, confirm, jadi ke tidak, jadi atau tidak
tell: saya bagitahu, saya beritahu, saya maklumkan, saya bagi tahu, beri jawapan, bagi jawapan, saya jawab, saya inform
conf: saya confirm, saya sahkan, saya putuskan, saya buat keputusan
when: nanti, lagi, semula, balik, kemudian, lepas ni, lepas tu, beberapa hari lagi
day: esok, malam ni, malam ini, petang ni, minggu depan, lusa
not: belum, tak, tidak
sure: pasti, confirm, sahkan, putus, putuskan, decide, janji, boleh janji, boleh confirm, tahu boleh
mull: fikir dulu, fikirkan dulu, fikir fikir, pertimbangkan, masih fikir, tengah fikir
park: tahan dulu, biar dulu, jangan confirm, jangan catat dulu, gantung dulu
there: sampai, tiba, lambat, lewat, depan pintu, dekat bawah
ask: hantar*, tolong, call saya, telefon saya, beritahu saya, maklumkan saya"),
    ("jv", "ring: tak telpon, tak telpun, kula telpon, telpon maneh, tak kabari
firm: konfirmasi, pesthi, mesthi, jawaban, wangsulan
tell: tak kandhani, tak kabari, kula kabari, tak wangsuli
conf: tak konfirmasi, tak putusake
when: mengko, maneh, malih, mangke, sesuk maneh
day: sesuk, mengko bengi, mbenjing, minggu ngarep
not: durung, dereng, ora, mboten
sure: mesthi, pesthi, mutusake, saged janji
mull: tak pikir, tak pikire, pikir pikir, kula pikir
there: tekan, telat, dumugi
ask: tulung, kirim*"),
    ("fil", "ring: tatawag, tatawagan, tawag ulit, tawag po ulit, tumawag ulit, magtetext, mag text, imemessage, babalikan ko, babalikan kita, balikan ko
firm: kumpirmahin, ikumpirma, makumpirma, i confirm, iconfirm, confirm, kumpirmasyon, final, pinal, sigurado, siguradong, sagot, kung tuloy
tell: sasabihin ko, sasabihan ko, sasabihan kita, ipapaalam ko, sasagutin ko, magbibigay ng sagot, ibibigay ko ang sagot
conf: kukumpirmahin ko, iko confirm ko, i confirm ko, magdedesisyon, desisyunan ko, pag desisyunan
when: mamaya, ulit, muli, sa susunod, sa ibang araw, pagkatapos, saka
day: bukas, mamayang gabi, sa gabi, sa susunod na linggo, sa makalawa
not: hindi, di, wala, hindi pa, di pa, wala pa
sure: sigurado kung, sigurado pa, desidido, nakakapagdesisyon, desisyon, confirmed, kumpirmado, final, pinal, maipangako, masabi, alam kung, fix
mull: pag iisipan, pagiisipan, pinag iisipan, iisipin ko, pag isipan, mag isip, nag iisip
park: huwag munang i final, wag munang i final, huwag munang isulat, nakabinbin, on hold muna, hold muna, naka hold
there: pagdating, dumating, nandiyan na, nandyan na, late, mahuli, mahuhuli, pinto, sa labas, sa baba
ask: padala*, i text mo, i text niyo, text niyo, tawagan mo, tawagan niyo, tawagan ninyo, pakitext, paki"),
    ("ceb", "ring: motawag ko, tawag ko balik, tawagan tika, motext ko, tawagan nako
firm: confirm, kumpirmar, final, sigurado, tubag
tell: ingnon tika, ingnon nako, pahibaloon tika, motubag ko
conf: i confirm nako, mokumpirma ko, magdesisyon ko
when: unya, balik, usab, sunod
day: ugma, karong gabii, sunod semana
not: dili, wala, dili pa, wala pa
sure: sigurado kung, desisyon, final, confirmed, kasaad
mull: hunahunaon, huna hunaon, maghunahuna
there: moabot, abot, late, ulahi
ask: padala*, i text ko, tawagi ko"),
    // ----- Latin script
    ("it", "ring: richiamo, la richiamo, vi richiamo, ti richiamo, richiamerò, la chiamo, vi chiamo, ti chiamo, chiamerò, risento, ci risentiamo, mi faccio sentire, mi faccio vivo, mi faccio viva, vi scrivo, le scrivo, ti scrivo, le mando, vi mando, vi ricontatto, la ricontatto, devo richiamare
firm: confermare, confermarle, confermarvi, conferma definitiva, la conferma, una conferma, confermo, risposta, con certezza, di sicuro, definitivo, definitiva, dirle se, dirvi se, dire se, se vengo, se riesco, se ce la faccio, per dirle, per dirvi
tell: le dico, vi dico, ti dico, le dirò, vi dirò, ti dirò, le faccio sapere, vi faccio sapere, ti faccio sapere, le rispondo, vi rispondo, le do una risposta, vi do una risposta, do una risposta, vi avviso, la avviso, le comunico
conf: confermo, confermerò, decido, deciderò, decidiamo, mi decido
when: dopo, più tardi, più avanti, poi, di nuovo, ancora, un'altra volta, tra qualche giorno, fra qualche giorno, tra un po, appena so, quando so, in seguito
day: domani, stasera, in serata, oggi pomeriggio, settimana prossima, la prossima settimana, dopodomani, nel weekend
not: non, niente, nulla, mica
sure: deciso, decisa, deciderò, sicuro ancora, sicura ancora, ancora sicuro, ancora sicura, sicuro di riuscire, sicura di riuscire, sicuro di poter, sicura di poter, confermare, confermato, prometto, garantire, garantisco, promettere, definitivo, dia per certa, dia per certo, dare per certo, dato per certo, so se, so ancora, certo ancora, impegnarmi, impegno
mull: ci penso, pensarci, ci devo pensare, devo pensarci, rifletterci, riflettere, ci rifletto, ci devo riflettere, sono indeciso, sono indecisa, valutare
park: in sospeso, in forse, resta in forse, lasci in sospeso, da confermare, non lo segni ancora, non mi segni ancora, non confermi ancora, con riserva, lasciamo stare per ora, in stand by
there: arrivo, arriverò, arrivato, arrivata, sotto casa, porta, fuori, ritardo, tardi arrivo, qui sotto, vicino
ask: mi manda, mi mandate, mi mandi, mandami, mi mandino, mi invia, mi inviate, mi conferma, mi confermate, mi richiama, mi richiamate, mi chiama, mi chiamate, mi avvisa, mi avvisate, mi fate sapere, mi fa sapere"),
    ("ca", "ring: torno a trucar, tornaré a trucar, us truco, li truco, et truco, trucaré, us trucaré, li trucaré, us torno a trucar, us escric, li escric, em poso en contacte
firm: confirmar, confirmar ho, confirmo, confirmació, resposta, segur que, amb seguretat, definitiu, definitiva, dir li si, dir vos si, dir si, si vinc, si puc
tell: li dic, us dic, et dic, li diré, us diré, li dono una resposta, us dono una resposta, donaré una resposta, l'aviso, us aviso, avisaré, us contesto, li contesto
conf: confirmo, confirmaré, decideixo, decidiré, ho decidim
when: després, més tard, més endavant, un altre cop, una altra vegada, d'aquí uns dies, una estona, quan ho sàpiga
day: demà, aquesta nit, aquest vespre, al vespre, aquesta tarda, la setmana que ve, demà passat
not: no, res, encara no
sure: decidit, decidida, he decidit, segur encara, segura encara, segur si, segura si, confirmat, confirmar encara, confirmar ara, confirmar ho, prometo, garantir, definitiu, sé si, sé encara, comprometre
mull: pensar m'ho, pensar ho, m'ho penso, m'ho pensaré, m'ho he de pensar, hi he de pensar, donar li una volta, m'ho rumio, rumiar
park: en suspens, a l'aire, queda pendent, deixem ho pendent, queda per confirmar, no m'apunti encara, no ho apunti encara, en pausa
there: arribi, arribo, arribaré, porta, fora, a baix, tard hi, retard
ask: m'envia, m'envieu, m'enviï, envieu me, envia me, em truca, em truqueu, m'avisa, m'aviseu, em confirma, em confirmeu"),
    ("gl", "ring: volvo chamar, volverei chamar, chámoo, chámolle, chamarei, chamo despois, chamo mañá, chamo máis tarde, escríbolle
firm: confirmar, confirmalo, confirmación, resposta, con certeza, definitivo, definitiva, dicirlle se, dicir se
tell: dígolle, direille, avísoo, avisarei, dou unha resposta, douvos unha resposta, contéstolle
conf: confirmo, decido, decidirei
when: despois, máis tarde, máis adiante, outra vez, de novo, nuns días, cando saiba
day: mañá, esta noite, esta tarde, a semana que vén, pasadomañá
not: non, nada, aínda non
sure: decidido, decidida, decidín, seguro aínda, segura aínda, seguro se, segura se, confirmado, confirmar aínda, confirmar agora, prometo, garantir, definitivo, sei se, sei aínda
mull: pensalo, pénsoo, téñoo que pensar, darlle unha volta
park: en suspenso, no aire, queda pendente, déixeo pendente, queda por confirmar, en pausa
there: chegue, chego, porta, fóra, abaixo, atraso
ask: mándeme, mándame, mándenme, envíeme, me manda*, me chama*, chámeme"),
    ("ro", "ring: vă sun, te sun, o să sun, o să vă sun, sun din nou, sun mai târziu, revin, revin eu, vă caut, vă contactez, vă scriu, vă dau un telefon, dau un telefon, revin cu un telefon
firm: confirm, să confirm, confirmare, confirmarea, răspuns, răspunsul, sigur dacă, final, definitiv, cu siguranță dacă, să vă spun, dacă vin, dacă pot, dacă ajung
tell: vă spun, îți spun, vă zic, îți zic, vă anunț, te anunț, vă răspund, vă dau un răspuns, vă dau răspunsul, vă comunic, dau de știre
conf: confirm, o să confirm, decid, o să decid, mă hotărăsc, mă decid
when: mai târziu, apoi, din nou, iar, încă o dată, peste câteva zile, după aceea, când știu, când aflu, ulterior
day: mâine, diseară, seara, după amiază, săptămâna viitoare, poimâine, în weekend
not: nu, nimic, încă nu
sure: hotărât, hotărâtă, decis, decisă, sigur încă, sigură încă, sigur dacă, sigură dacă, confirmat, confirma acum, confirma încă, pot confirma, vă pot confirma, promit, garanta, garantez, definitiv, știu dacă, știu încă, știu sigur
mull: mă gândesc, mă mai gândesc, să mă gândesc, gândi, mă mai gândi, stau pe gânduri, reflectez
park: în suspans, în aer, în așteptare, de confirmat, nu mă treceți încă, nu treceți încă, cu semnul întrebării, sub rezervă
there: ajung, ajuns, întârzii, întârziu, ușă, ușa, afară, jos, aproape
ask: trimiteți mi, trimite mi, îmi trimiteți, îmi trimite, mă sunați, sunați mă, îmi confirmați, îmi spuneți, mă anunțați, anunțați mă"),
    ("nl", "ring: ik bel, bel ik, bel nog, bel even, bel terug, bel u, bel je, terugbellen, ik app, ik mail, ik stuur, laat van me horen, laat ik van me horen, neem contact, kom erop terug, kom er nog op terug, kom ik op terug
firm: bevestigen, te bevestigen, bevestiging, definitief, definitieve, zeker te weten, uitsluitsel, antwoord, of het echt, of het doorgaat, of ik kom, of het lukt, vast te leggen, vastleggen
tell: zeg ik, ik zeg het, laat ik weten, laat het weten, laat het u weten, laat het je weten, laat u weten, geef ik door, geef uitsluitsel, geef antwoord, geef u antwoord, antwoord ik, geef ik antwoord
conf: bevestig, bevestig ik, beslis, beslis ik, besluit ik, ik besluit, hak de knoop
when: later, nog, nog een keer, opnieuw, weer, nog even, straks, daarna, over een paar dagen, als ik het weet, zodra ik het weet, terug
day: morgen, vanavond, vanmiddag, volgende week, overmorgen, in het weekend
not: niet, niets, nog niet, geen
sure: besloten, beslist, zeker of, zeker weten, helemaal zeker, honderd procent, bevestigen, bevestigd, beloven, garanderen, vastleggen, vast, definitief, toezeggen, met zekerheid
mull: over nadenken, erover nadenken, nadenken, denk erover, denk er nog, een nachtje over slapen, overwegen, twijfel nog, ik twijfel
park: in de lucht, onder voorbehoud, op losse schroeven, laat het nog even, laat maar even open, zet het nog niet, schrijf me nog niet, met potlood, in de wacht
there: aankom, aangekomen, deur, buiten, beneden, te laat, later kom, onderweg, er ben, in de buurt
ask: stuurt u me, stuur me, stuur mij, stuurt u mij, stuurt u, belt u me, bel me, laat me weten, laat mij weten, kunt u, kun je"),
    ("af", "ring: ek bel, bel ek, bel terug, bel weer, terugbel, ek laat hoor, kom terug na jou, kom terug na u, ek stuur
firm: bevestig, te bevestig, bevestiging, finaal, finale, antwoord, vir seker, definitief, of ek kom, of dit werk
tell: ek sê, sê ek, laat weet, laat jou weet, laat u weet, gee antwoord, antwoord ek
conf: bevestig, besluit, ek besluit
when: later, weer, nog, weer eens, daarna, oor n paar dae, as ek weet
day: môre, vanaand, vanmiddag, volgende week, oormôre
not: nie, nog nie, niks
sure: besluit, seker of, bevestig, belowe, waarborg, finaal, vir seker, honderd persent
mull: daaroor dink, oor dink, dink daaroor, bietjie dink, twyfel nog
park: in die lug, hou dit eers, los dit eers, onder voorbehoud
there: daar aankom, aankom, deur, buite, laat is, onderweg
ask: stuur vir my, stuur my, bel my, laat my weet, kan jy, kan u"),
    ("sv", "ring: jag ringer, ringer jag, ringer upp, ringer tillbaka, ringer igen, hör av mig, hör jag av mig, återkommer, återkommer jag, jag smsar, jag mejlar, jag skriver
firm: bekräfta, bekräftelse, säkert besked, slutgiltigt, slutgiltig, definitivt besked, besked, svar, om jag kommer, om det går, om det funkar, säkert om
tell: säger till, säger jag, meddelar, meddelar jag, ger besked, ger ett, lämnar besked, svarar jag, låter dig veta, låter er veta
conf: bekräftar, bestämmer mig, bestämmer jag mig, beslutar
when: senare, igen, sen, sedan, en gång till, på nytt, om några dagar, när jag vet, närmare
day: imorgon, i morgon, ikväll, i kväll, nästa vecka, i eftermiddag, i helgen, i övermorgon
not: inte, inget, aldrig, ännu inte
sure: bestämt, bestämt mig, säkert än, säker än, helt säker, helt säkert, hundra procent, bekräfta, bekräftat, lova, garantera, spikat, spika, klart än, säga säkert, vet om
mull: fundera på saken, fundera lite, fundera på det, funderar på det, funderar fortfarande, tänka på det, tänka över, tänker på saken, sova på saken, tveksam, velar
park: hänga i luften, preliminärt, med reservation, avvakta, avvaktar, låt det vara så länge, skriv inte upp mig, vänta med att boka
there: framme, är där, dörren, utanför, sen till, försenad, på väg, kommer fram, där nere
ask: skicka mig, skickar du, skickar ni, kan du skicka, kan ni skicka, ring mig, ringer du, ringer ni, meddela mig, hör av er, hör av dig, säg till mig"),
    ("nb", "ring: jeg ringer, ringer jeg, ringer tilbake, ringer igjen, ringer opp, tar kontakt, tar jeg kontakt, hører fra meg, kommer tilbake til deg, sender jeg, jeg sender, kommer tilbake til dere
firm: bekrefte, bekreftelse, sikkert svar, endelig, endelig svar, beskjed, svar, om jeg kommer, om det går, om det passer, helt sikkert om
tell: sier fra, sier ifra, sier jeg, gir beskjed, gir svar, gir deg, gir dere, svarer jeg, lar deg vite, lar dere få vite
conf: bekrefter, bestemmer meg, bestemmer jeg meg, avgjør
when: senere, igjen, seinere, en gang til, på nytt, om noen dager, når jeg vet, nærmere, etterpå
day: i morgen, i kveld, neste uke, i ettermiddag, i helgen, i overmorgen, utpå kvelden
not: ikke, ingenting, aldri
sure: bestemt, bestemt meg, sikkert ennå, sikker ennå, helt sikker, helt sikkert, hundre prosent, bekrefte, bekreftet, love, garantere, spikret, avklart, si sikkert, vet om, klart ennå
mull: tenke på det, tenke meg om, tenke over, tenker på det, sove på det, vurdere, vurderer, usikker på om
park: på vent, i det blå, foreløpig bare, med forbehold, vent med å, la det ligge, ikke skriv meg opp, ikke sett meg opp
there: er framme, er fremme, er der, døra, døren, utenfor, forsinket, på vei, kommer fram, nede
ask: send meg, sender du, sender dere, kan du sende, kan dere sende, ring meg, ringer du, gi meg beskjed, si fra til meg"),
    ("da", "ring: jeg ringer, ringer jeg, ringer tilbage, ringer igen, ringer op, tager kontakt, vender tilbage, vender jeg tilbage, hører fra mig, jeg skriver, skriver jeg
firm: bekræfte, bekræftelse, endeligt, endeligt svar, sikkert svar, besked, svar, om jeg kommer, om det går, om det passer
tell: siger til, siger jeg, giver besked, giver svar, giver jer, giver dig, svarer jeg, lader dig vide, lader jer vide
conf: bekræfter, beslutter, beslutter jeg, bestemmer mig, bestemmer jeg mig
when: senere, igen, en gang til, på ny, om nogle dage, om et par dage, når jeg ved, nærmere, bagefter
day: i morgen, i aften, næste uge, i eftermiddag, i weekenden, i overmorgen
not: ikke, intet, aldrig
sure: bestemt, besluttet, sikkert endnu, sikker endnu, helt sikker, helt sikkert, hundrede procent, bekræfte, bekræftet, love, garantere, på plads, afklaret, sige med sikkerhed, ved om, endeligt
mull: tænke over, tænke på det, tænker over, tænke mig om, sove på det, overveje, overvejer, i tvivl
park: på standby, i luften, med forbehold, vent med at, lad det ligge, skriv mig ikke op, foreløbigt
there: er fremme, er der, døren, udenfor, forsinket, på vej, kommer frem, nedenunder
ask: send mig, sender du, sender i, kan du sende, kan i sende, ring til mig, ringer du, giv mig besked"),
    ("is", "ring: ég hringi, hringi aftur, hringi til baka, hringi í þig, hringi í ykkur, hef samband, heyri í þér, heyri í ykkur, ég sendi
firm: staðfesta, staðfestingu, staðfesting, endanlegt, endanlega, svar, örugglega hvort, hvort ég kem, hvort þetta
tell: læt vita, læt þig vita, læt ykkur vita, segi þér, segi ykkur, svara þér, gef svar, gef ykkur svar
conf: staðfesti, ákveð mig, ákveð, ákveð þetta
when: seinna, aftur, síðar, á eftir, eftir nokkra daga, þegar ég veit, betur
day: á morgun, í kvöld, næstu viku, í næstu viku, eftir hádegi í dag, um helgina
not: ekki, ekkert, aldrei
sure: ákveða, ákveðin, ákveðinn, ákveðið, búin að ákveða, búinn að ákveða, viss enn, viss ennþá, alveg viss, víst enn, staðfest, staðfesta, lofað, lofa, öruggt
mull: hugsa málið, hugsa um þetta, hugsa þetta, hugsa um það, velta þessu fyrir mér, íhuga
park: í lausu lofti, á bið, með fyrirvara, ekki bóka strax, ekki skrá mig strax
there: kem á staðinn, kominn, komin, sein, seinn, fyrir utan, dyrnar, á leiðinni
ask: sendu mér, senda mér, hringdu í mig, láttu mig vita, getur þú, geturðu"),
    ("fi", "ring: soitan, soittelen, soitan takaisin, soitan uudestaan, soitan uudelleen, palaan asiaan, otan yhteyttä, laitan viestiä, laitan viestin, soittaa takaisin
firm: vahvistaa, vahvistaakseni, vahvistan, vahvistus, varmistaa, varman vastauksen, varma vastaus, lopullinen, lopullisen, lopullisesti, vastauksen, vastaus, varmasti tulenko, tulenko, pääsenkö, onnistuuko
tell: ilmoitan, kerron, annan vastauksen, annan varman, vastaan teille, vastaan sinulle, sanon sitten, annan tiedon, infoan
conf: vahvistan, päätän, päätän sen, teen päätöksen
when: myöhemmin, uudestaan, uudelleen, vielä, taas, sitten, parin päivän päästä, muutaman päivän päästä, kun tiedän, jälkeenpäin, lähempänä
day: huomenna, illalla, tänä iltana, ensi viikolla, iltapäivällä, viikonloppuna, ylihuomenna
not: en, ei, en vielä, ei vielä, emme
sure: päättänyt, päättää, varma, varmaa, varmaksi, varmistaa, vahvistaa, luvata, lupaa, taata, sitoutua, tiedä vielä, tiedä pääsenkö, lopullista, osaa sanoa, osaa vielä
mull: miettiä, mietin, mietin vielä, harkita, harkitsen, pohtia, pohdin, epäröin, nukkua yön yli
park: auki toistaiseksi, ilmassa, alustavasti vain, varauksella, älkää merkitkö, älä merkitse, pidetään avoinna, jätetään vielä
there: perillä, saavun, olen siellä, ovella, oven, ulkona, myöhässä, myöhästyn, matkalla, alhaalla
ask: lähetä, lähetättekö, lähettäkää, lähetätkö, soita minulle, soittakaa minulle, ilmoita minulle, ilmoittakaa minulle, voitko, voitteko"),
    ("et", "ring: helistan, helistan tagasi, helistan uuesti, võtan ühendust, kirjutan, annan märku, saadan sõnumi
firm: kinnitada, kinnitamiseks, kinnitan, kinnitus, kinnituse, lõplik, lõpliku, lõplikult, vastuse, vastus, kindlalt öelda, kindla vastuse, kas tulen, kas saan
tell: ütlen, annan teada, annan vastuse, vastan teile, vastan sulle, teatan, annan märku
conf: kinnitan, otsustan, otsustame
when: hiljem, uuesti, veel, pärast, jälle, mõne päeva pärast, paari päeva pärast, kui tean, siis
day: homme, õhtul, täna õhtul, järgmisel nädalal, pärastlõunal, nädalavahetusel, ülehomme
not: ei, pole, veel ei, mitte
sure: otsustanud, kindel, kindlalt, kinnitada, kinnitatud, lubada, luba, garanteerida, tea kas, tea veel, lõplik
mull: mõelda, mõtlen, mõtlen veel, järele mõelda, kaaluda, kaalun, kahtlen, kõhklen
park: lahtiseks, õhku, ootele, reservatsiooniga, ärge pange kirja, ära pane kirja
there: kohale, kohal, jõuan, ukse, väljas, hilinen, hiljaks, teel
ask: saatke, saada mulle, saatke mulle, helistage mulle, helista mulle, andke mulle teada, anna mulle teada, kas saate"),
    ("hu", "ring: visszahívom, visszahívlak, felhívom, felhívlak, hívom, hívni fogom, telefonálok, visszatelefonálok, jelentkezem, írok, küldök üzenetet, keresem majd
firm: megerősíteni, megerősítem, megerősítés, megerősítése, visszaigazolni, visszaigazolom, biztosan tudom, biztosat, biztos választ, végleges, véglegesen, választ, válasz, tudok e, tudom e, megyek e, jó e
tell: megmondom, szólok, szólni fogok, választ adok, adok választ, visszajelzek, értesítem, megírom, tudatom
conf: megerősítem, visszaigazolom, eldöntöm, döntök, eldöntjük
when: később, majd, még, még egyszer, újra, ismét, utána, pár nap múlva, néhány nap múlva, ha tudom, amint tudom
day: holnap, este, ma este, jövő héten, délután, a hétvégén, holnapután, estig
not: nem, még nem, nincs, semmi
sure: döntöttem, döntöttem el, eldöntve, biztos, biztosra, biztosat, ígérek, ígérem, ígérhetem, garantálom, garantálni, erősíthetem, tudom megerősíteni, végleges, vállalom biztosan, tudom még, tudom biztosan
mull: átgondolom, átgondolni, gondolkodom, gondolkodnom, gondolkozom, gondolkoznom, még gondolkodom, meggondolom, hezitálok, vacillálok
park: függőben, feltételesen, ceruzával, ne írja be, ne írja be még, ne véglegesítse, hagyjuk függőben, fenntartással
there: odaértem, odaérek, megérkez*, érkezem, ajtó, ajtónál, kint, kések, késem, késni, lent, úton
ask: küldjön, küldjenek, küldj, küldene, hívjon, hívjanak, hívj, írjon, szóljon, szóljanak, tudna, tudnának"),
    ("pl", "ring: oddzwonię, zadzwonię, zadzwonię jeszcze, odezwę się, dam znać telefonicznie, przedzwonię, napiszę, skontaktuję się, zadzwonić, oddzwonić, zdzwonimy się
firm: potwierdzić, potwierdzenie, potwierdzę, potwierdzam, na pewno powiedzieć, na pewno, ostatecznie, ostateczną, ostateczna, odpowiedź, czy przyjdę, czy dam radę, czy mogę, żeby powiedzieć, wiążąco
tell: powiem, dam znać, dam odpowiedź, dam ostateczną, dam konkretną, odpowiem, poinformuję, przekażę, dam panu znać, dam pani znać, dam państwu znać, powiem państwu, państwu powiem
conf: potwierdzę, zdecyduję, zdecydujemy, zdecyduję się, postanowię
when: później, potem, jeszcze raz, ponownie, znowu, za parę dni, za kilka dni, jak będę wiedział, jak będę wiedziała, bliżej terminu, kiedy indziej
day: jutro, wieczorem, dziś wieczorem, dzisiaj wieczorem, w przyszłym tygodniu, po południu, pojutrze, w weekend
not: nie, jeszcze nie, nic nie, nic
sure: zdecydowałem, zdecydowałam, zdecydowany, zdecydowana, obiecuję, obiecać, gwarantuję, zagwarantować, potwierdzić, potwierdzone, potwierdzam, pewny czy, pewna czy, pewne jeszcze, jest pewne, wiem czy, wiem jeszcze, wiem na pewno, ostateczne, powiedzieć na pewno
mull: się zastanowić, zastanowię się, jeszcze się zastanawiam, przemyśleć, przemyślę, pomyśleć, pomyślę, waham się, rozważyć
park: w zawieszeniu, pod znakiem zapytania, na razie bez, na razie nie zapisywać, nic pewnego, proszę jeszcze nie, niech pan jeszcze nie, niech pani jeszcze nie, wstępnie tylko, do potwierdzenia, ołówkiem
there: dojadę, dotrę, przyjadę, będę na miejscu, na miejscu, drzwi, drzwiami, spóźnię, spóźnię się, pod domem, na dole, w drodze
ask: proszę wysłać, proszę przysłać, wyśle pan, wyśle pani, przyśle, niech pan zadzwoni, niech pani zadzwoni, proszę zadzwonić, proszę o potwierdzenie, proszę dać, wyślijcie, przyślijcie"),
    ("cs", "ring: zavolám, ještě zavolám, zavolám zpátky, zavolám znovu, ozvu se, se ozvu, brnknu, napíšu, pošlu zprávu, budu volat, zavolat
firm: potvrdit, potvrzení, potvrdím, potvrzuji, konečnou, konečná, definitivní, definitivně, závazně, odpověď, jistě říct, najisto, jestli přijdu, jestli můžu, jestli to
tell: řeknu, dám vědět, dám vám vědět, dám odpověď, dám vám, odpovím, sdělím, informuju, informuji
conf: potvrdím, rozhodnu, rozhodnu se, rozhodneme, se rozhodnu
when: později, potom, pak, ještě, znovu, ještě jednou, zase, za pár dní, za několik dní, až budu vědět, blíž k termínu, časem
day: zítra, večer, dnes večer, příští týden, odpoledne, pozítří, o víkendu
not: ne, ještě ne, nic, není, nejsem, nemám
sure: rozhodnutý, rozhodnutá, rozhodnuto, rozhodl, rozhodla, jisté, jistý jestli, jistá jestli, jistý ještě, jistá ještě, potvrzené, potvrzeno, definitivní, najisto
mull: rozmyslet, rozmyslím, si to promyslím, promyslet, přemýšlím, přemýšlet, zvážit, zvážím, váhám, popřemýšlím
park: otevřené zatím, zatím otevřené, ve vzduchu, pod otazníkem, nerozhodl, nerozhodla, nemůžu potvrdit, nemůžu slíbit, neslibuju, neslibuji, nevím jestli, zatím nepište, nepište mě, ještě nezapisujte, nezapisujte, nezávazně, zatím nepotvrzujte
there: dorazím, přijedu, přijdu k, budu na místě, na místě, dveřmi, dveří, zpozdím, opozdím, dole, cestou
ask: pošlete mi, pošli mi, pošlete, zavolejte mi, zavolej mi, dejte mi vědět, napište mi, můžete mi"),
    ("sk", "ring: zavolám, ešte zavolám, zavolám späť, zavolám znova, ozvem sa, sa ozvem, napíšem, budem volať, pošlem správu
firm: potvrdiť, potvrdenie, potvrdím, potvrdzujem, konečnú, konečná, definitívne, definitívnu, záväzne, odpoveď, naisto, či prídem, či môžem
tell: poviem, dám vedieť, dám vám vedieť, dám odpoveď, dám vám, odpoviem, oznámim
conf: potvrdím, rozhodnem, rozhodnem sa, sa rozhodnem
when: neskôr, potom, ešte, znova, znovu, ešte raz, zase, o pár dní, o niekoľko dní, keď budem vedieť
day: zajtra, večer, dnes večer, budúci týždeň, poobede, pozajtra, cez víkend
not: nie, ešte nie, nič, nie je, nie som
sure: rozhodnutý, rozhodnutá, rozhodnuté, isté, istý či, istá či, istý ešte, istá ešte, potvrdené, definitívne
mull: rozmyslieť, rozmyslím, premyslieť, premyslím, premýšľam, zvážiť, zvážim, váham, porozmýšľam
park: zatiaľ otvorené, vo vzduchu, pod otáznikom, nerozhodol, nerozhodla, nemôžem potvrdiť, nemôžem sľúbiť, nesľubujem, neviem či, zatiaľ nepíšte, ešte nezapisujte, nezáväzne
there: dorazím, prídem k, budem na mieste, na mieste, dverami, dverí, meškať, meškám, dole, cestou
ask: pošlite mi, pošli mi, pošlite, zavolajte mi, dajte mi vedieť, napíšte mi, môžete mi"),
    ("sl", "ring: pokličem, poklical bom, poklicala bom, bom poklical, bom poklicala, pokličem nazaj, se oglasim, oglasim se, se bom oglasil, se bom oglasila, pišem vam, napišem
firm: potrdil, potrdila, potrdim, potrditi, potrditev, dokončno, dokončen, odgovor, zagotovo, za gotovo, ali pridem, ali lahko pridem
tell: povem, bom povedal, bom povedala, sporočim, bom sporočil, bom sporočila, dam vedeti, odgovorim, dam odgovor
conf: potrdim, bom potrdil, bom potrdila, odločim, se odločim, se bom odločil, se bom odločila
when: kasneje, pozneje, potem, še enkrat, spet, ponovno, še, čez nekaj dni, čez par dni, ko bom vedel, ko bom vedela
day: jutri, zvečer, nocoj, naslednji teden, popoldne, pojutrišnjem, čez vikend
not: ne, nisem, ni, še ne, še nisem, nič
sure: odločil, odločila, odločen, odločena, prepričan če, prepričana če, prepričan ali, prepričana ali, sigurno še, gotovo še, potrjeno, morem potrditi, morem obljubiti, obljubim, vem če, vem ali, vem še
mull: premislil, premislila, premislim, premisliti, razmislil, razmislila, razmislim, razmišljam, omahujem
park: v zraku, pod vprašajem, na čakanju, pustiva odprto, pustite odprto, ne vpisujte še, s pridržkom
there: prispem, pridem do, bom tam, zamujam, zamudil, zamudila, pred vrati, vrati, spodaj, na poti
ask: pošljite mi, pošlji mi, pokličite me, pokliči me, sporočite mi, mi pošljete"),
    ("hr", "ring: nazvat ću, zvat ću, javit ću se, javim se, javiću se, zvaću, pozvaću, pozvat ću, nazvaću, zovem vas, zovem opet, ponovno zovem, čujemo se, pisat ću, da se javim, ću nazvati, ću zvati, ću se javiti, ću vas nazvati
firm: potvrdim, da potvrdim, potvrdu, potvrda, potvrditi, potvrdio, potvrdila, konačno, konačan, sigurno da kažem, odgovor, dolazim li, mogu li, da li mogu, da li dolazim, zasigurno
tell: reći ću, kazat ću, da vam kažem, ću vam reći, javit ću, javiću, ću vam javiti, dat ću odgovor, daću odgovor, dat ću vam, daću vam, obavijestit ću, odgovorit ću, obavestiću
conf: potvrdit ću, potvrdiću, ću potvrditi, odlučit ću, odlučiću, ću odlučiti, odlučim
when: kasnije, poslije, posle, ponovno, ponovo, opet, još jednom, za par dana, za koji dan, kad budem znao, kad budem znala, naknadno
day: sutra, večeras, navečer, uveče, sljedeći tjedan, idući tjedan, sledeće nedelje, prekosutra kažem, preko vikenda
not: ne, nisam, nije, još ne, još nisam, neću, ništa
sure: odlučio, odlučila, odlučeno, siguran jesam, sigurna jesam, siguran hoću, sigurna hoću, siguran da li, sigurna da li, siguran mogu, sigurna mogu, obećavam, obećati, jamčim, garantiram, garantujem, potvrđeno, mogu potvrditi, mogu da potvrdim, mogu obećati, znam hoću, znam mogu, znam da li, konačno
mull: razmislim, razmisliti, razmislit ću, razmisliću, razmišljam, promislim, promisliti, dvoumim se, premišljam
park: pod upitnikom, u zraku, na čekanju, ostavimo otvoreno, ostavite otvoreno, nemojte još, s rezervom, sa rezervom, uvjetno
there: stignem, dođem do, kasnim, zakasnim, ispred, vrata, dolje, dole, na putu
ask: pošaljite mi, pošalji mi, javite mi, javi mi, nazovite me, pozovite me, možete li mi"),
    ("sq", "ring: ju marr, të marr, do të marr, do ju marr, do t'ju marr, do telefonoj, do të telefonoj, marr prapë, marr përsëri, do shkruaj, do t'ju shkruaj, do kontaktoj
firm: konfirmoj, të konfirmoj, konfirmim, konfirmimin, përgjigje, përgjigjen, përfundimtare, përfundimtarisht, me siguri nëse, nëse vij, nëse mundem
tell: ju them, të them, do ju them, do t'ju them, ju njoftoj, do ju njoftoj, ju lajmëroj, do t'ju lajmëroj, jap përgjigje, ju përgjigjem
conf: do konfirmoj, do ta konfirmoj, konfirmoj, vendos, do vendos, do të vendos
when: më vonë, pastaj, përsëri, prapë, sërish, pas disa ditësh, kur ta di, më pas
day: nesër, sonte, në mbrëmje, javën tjetër, pasnesër, pasdite
not: nuk, s, nuk e, asgjë, ende nuk
sure: vendosur, kam vendosur, sigurt nëse, sigurt ende, konfirmoj, konfirmuar, premtoj, garantoj, di nëse, di ende, them me siguri
mull: mendohem, të mendohem, ta mendoj, e mendoj, do ta mendoj, po mendohem, ngurroj
park: në pritje, pezull, lëreni hapur, mos e shënoni, me rezervë
there: të arrij, arrij, mbërrij, vonohem, vonë te, derës, dera, jashtë, poshtë
ask: më dërgoni, më dërgo, më telefononi, më merrni, më njoftoni, më thoni"),
    ("lt", "ring: perskambinsiu, paskambinsiu, dar paskambinsiu, susisieksiu, parašysiu, skambinsiu, paskambinti
firm: patvirtinti, patvirtinimą, patvirtinimas, patvirtinsiu, galutinį, galutinis, galutinai, atsakymą, atsakymas, tikrai pasakyti, ar ateisiu, ar galėsiu
tell: pasakysiu, pranešiu, atsakysiu, duosiu atsakymą, duosiu žinoti, informuosiu
conf: patvirtinsiu, nuspręsiu, apsispręsiu
when: vėliau, paskui, dar kartą, vėl, dar, po kelių dienų, kai žinosiu, tada
day: rytoj, vakare, šįvakar, kitą savaitę, poryt, savaitgalį
not: ne, dar ne, nieko
sure: nusprendęs, nusprendusi, tikras ar, tikra ar, tikra dar, tikras dar, patvirtinta, galutinis
mull: pagalvoti, pagalvosiu, apgalvoti, apgalvosiu, galvoju dar, dvejoju, abejoju, pasvarstyti, pasvarstysiu
park: nenusprendžiau, neapsisprendžiau, negaliu patvirtinti, negaliu pažadėti, nežadu, nežinau ar, palikime atvirą, palikite atvirą, kabo ore, su išlyga, nerašykite dar
there: atvyksiu, atvažiuosiu, būsiu vietoje, vietoje, durų, durys, vėluosiu, vėluoju, lauke, apačioje
ask: atsiųskite, atsiųsk, paskambinkite man, parašykite man, praneškite man, ar galite"),
    ("lv", "ring: atzvanīšu, piezvanīšu, pārzvanīšu, vēl piezvanīšu, sazināšos, uzrakstīšu, zvanīšu, piezvanīt
firm: apstiprināt, apstiprinājumu, apstiprinājums, apstiprināšu, galīgo, galīgi, atbildi, atbilde, droši pateikt, noteikti pateikt, vai būšu, vai varēšu, vai tikšu
tell: pateikšu, paziņošu, atbildēšu, došu atbildi, došu ziņu, informēšu
conf: apstiprināšu, izlemšu, izdomāšu
when: vēlāk, pēc tam, vēlreiz, atkal, vēl, pēc dažām dienām, kad zināšu, tad
day: rīt, vakarā, šovakar, nākamnedēļ, parīt, pēcpusdienā
not: ne, vēl ne, neko, nav
sure: izlemts, izlēmis, izlēmusi, drošs vai, droša vai, droši vēl, apstiprināts, skaidrs vēl
mull: padomāt, padomāšu, apdomāt, apdomāšu, pārdomāt, vēl domāju, šaubos
park: neesmu izlēmis, neesmu izlēmusi, nevaru apstiprināt, nevaru apsolīt, nesolu, nezinu vai, atstājam atvērtu, atstājiet atvērtu, gaisā, nerakstiet vēl
there: ieradīšos, atbraukšu, būšu klāt, būšu uz vietas, durvīm, durvju, kavēšos, kavēju, ārā, lejā
ask: atsūtiet, atsūti, piezvaniet man, uzrakstiet man, paziņojiet man, vai varat"),
    ("tr", "ring: ararım, arayacağım, arayayım, arayıp, tekrar ararım, geri ararım, geri arayacağım, dönüş yaparım, dönüş yapacağım, dönerim, size dönerim, döneceğim, mesaj atarım, yazarım, ulaşırım
firm: kesin, kesinleştireyim, kesinleştiririm, kesinleştirmek, kesinleştireceğim, onaylamak, onaylayacağım, onay, teyit, netleştiririm, netleştireceğim, son kararımı, kararımı, cevabımı, cevap, gelip gelemeyeceğimi, gelip gelmeyeceğimi
tell: söylerim, söyleyeceğim, söyleyeyim, haber veririm, haber vereceğim, haber vereyim, bildiririm, bildireceğim, cevap veririm, cevap vereceğim, cevap vereyim, bilgi veririm, bilgi vereceğim
conf: onaylarım, onaylayacağım, teyit ederim, teyit edeceğim, karar veririm, karar vereceğim, karar vereyim, karar verip
when: sonra, daha sonra, tekrar, yeniden, bir daha, yine, birkaç gün, bir iki gün, öğrenince, belli olunca, ileride
day: yarın, akşam, bu akşam, haftaya, gelecek hafta, öğleden sonra dönerim, hafta sonu
last: 1
not: değil, değilim, yok, vermedim, veremedim, veremem, veremiyorum, edemem, edemiyorum
sure: kesin, belli, karar, emin, net, söz, garanti, teyit, kesin söz, kesin bir şey
mull: düşüneyim, düşünmem, düşünmem lazım, düşünüp, düşüneceğim, düşünürüm, düşünüyorum hala, kararsızım, tereddüt
park: askıda, şimdilik kalsın, beklemede, havada kalsın, şimdilik yazmayın, henüz yazmayın, kesinleştirmeyin, onaylamayın, ihtimal olarak
there: gelince, vardığımda, varınca, ulaşınca, kapıda, kapının, geç kal*, geciki*, gecike*, dışarıda, aşağıda, yoldayım
ask: gönderin, gönderir misiniz, gönderirseniz, atar mısınız, atın, beni arayın, beni arar, bana haber, bana söyleyin, bana bildirin, yollayın, yollar mısınız"),
    ("az", "ring: zəng edərəm, zəng edəcəyəm, zəng edib, zəng vurub, zəng vuraram, zəng vuracağam, yenidən zəng, yazaram, əlaqə saxlayaram, əlaqə saxlayacağam
firm: dəqiq, təsdiq, təsdiqləmək, təsdiqləyərəm, təsdiqləyim, qəti, son qərar, cavab, cavabımı, gəlib gəlməyəcəyimi
tell: deyərəm, deyəcəyəm, xəbər verərəm, xəbər verəcəyəm, bildirərəm, bildirəcəyəm, cavab verərəm, cavab verəcəyəm
conf: təsdiqləyərəm, təsdiqləyəcəyəm, qərar verərəm, qərar verəcəyəm, qərar verib
when: sonra, yenidən, bir də, təkrar, bir neçə gün, biləndə
day: sabah, axşam, bu axşam, gələn həftə
last: 1
not: deyil, deyiləm, yox, verməmişəm, bilmirəm
sure: dəqiq, qəti, qərar, əmin, təsdiq
mull: düşünüm, düşünməliyəm, düşünüb, düşünərəm, fikirləşim, fikirləşərəm, fikirləşib, tərəddüd
park: hələlik qalsın, hələ yazmayın, təsdiqləməyin hələ, açıq qalsın
there: çatanda, gələndə, gecik*, qapıda, qapının, aşağıda
ask: göndərin, göndərərsiniz, mənə zəng, mənə yazın, mənə deyin, mənə xəbər"),
    ("eu", "ring: deituko dut, berriro deituko, deituko dizut, deituko dizuet, idatziko dizut, harremanetan jarriko
firm: baieztatzeko, baieztatuko, baieztapena, behin betiko, erantzuna, erantzun, ziur esateko, ziur esango
tell: esango dizut, esango dizuet, jakinaraziko dizut, jakinaraziko dizuet, erantzungo dizut, abisatuko
conf: baieztatuko dut, erabakiko dut, erabakiko dugu
when: gero, beranduago, berriro, ostera, egun batzuk barru, aurrerago
day: bihar, gaur gauean, iluntzean, datorren astean
last: 1
not: ez, ez dut, gabe
sure: erabaki, ziur, seguru, baieztatu
mull: pentsatuko dut, pentsatu behar, pentsatzen ari, hausnartu
park: airean, zintzilik, zabalik utzi
there: iristean, heltzean, berandu iri*, atean
ask: bidali, bidaliko didazu, deitu niri, esadazu"),
    ("sw", "ring: nitapiga, nitapiga tena, nitapiga simu, nitakupigia, nitawapigia, nitawasiliana, nitatuma ujumbe, nitarudi kwako
firm: kuthibitisha, nithibitishe, uthibitisho, jibu, jibu la mwisho, la mwisho, uhakika, hakika kama, kama nitakuja
tell: nitakuambia, nitawaambia, nitakujulisha, nitawajulisha, nitatoa jibu, nitakujibu, nitawajibu, kutoa jibu
conf: nitathibitisha, nitaamua, tutaamua
when: baadaye, tena, halafu, baada ya siku, siku chache, nikijua
day: kesho, jioni, usiku, leo jioni, wiki ijayo, kesho kutwa
not: sijui, si, bado
sure: kama nitaweza, uhakika, hakika, sijaamua, sijathibitisha
mull: nifikirie, nitafikiria, nafikiria, kufikiria, natafakari
park: sijaamua, sina uhakika, siwezi kuthibitisha, siwezi kuahidi, iache kwanza, usiandike bado, usithibitishe bado
there: nikifika, nitakapofika, nimefika, nikichelewa, nitachelewa, mlangoni, nje, chini
ask: nitumie, nitumieni, nipigie, nipigieni, niambie, nijulishe, tafadhali tuma"),
];
