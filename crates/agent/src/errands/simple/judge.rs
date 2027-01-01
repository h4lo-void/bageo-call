// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

//! What no list of words can tell in every language, asked of the small text model in one
//! short question each: whether the other side has just offered or tied it to something the
//! errand does not have, whether what the AI is about to say takes that, and, before the
//! dial, whether the owner's own words say that a wish is not needed. (A lunch shop was out
//! of chicken; "then make it fish for me, we pay cash" went out, and no list had it.)
//!
//! Each question has a limit: what is not answered in time is not known, and whoever asked
//! takes that for the worse of the two.

use std::sync::{Arc, OnceLock};
use std::time::Duration;

use serde_json::{json, Value};

/// The models asked, the best at these questions first (measured on the lines of the trials,
/// where it was also the quicker one).
const MODELS: [&str; 3] = ["gemini-3.1-flash-lite", crate::model_plan::FLASH_LITE_LATEST, "gemini-3-flash-preview"];

/// The longest a question on the call is waited for, and after how long a second model is
/// asked beside the first.
const ON_CALL: Duration = Duration::from_millis(1_800);
const BESIDE: Duration = Duration::from_millis(600);
/// The same before the dial.
const BEFORE: Duration = Duration::from_secs(4);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum About {
    /// What the other side has just said.
    Theirs,
    /// What the AI is about to say, as far as it has come.
    Reply,
}

#[derive(Clone, Debug)]
pub(crate) struct Ask {
    pub id: u64,
    pub about: About,
    /// What the call may say of the errand.
    pub errand: String,
    pub theirs: String,
    pub reply: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Says {
    /// Theirs: nothing but what the errand has.
    Nothing,
    /// They offer, change, add or tie it to something the errand does not have.
    Beyond,
    /// They ask for a detail of the person that the errand does not give.
    Detail,
    /// The reply: it takes nothing and makes nothing up.
    Fine,
    Takes,
    /// It tells them something of the person that the AI was not given.
    Invents,
    /// It does not show yet what it does.
    Unclear,
}

const THEIRS: &str = "An AI assistant is on the phone with a shop, a clinic or the like to get one errand done for a person. You get the errand, what the AI may go along with, and what the other side has just said, in any language, as a machine wrote it down (small mistakes of hearing are possible).\n\
Question: if the AI now simply said \"yes, please\", would the person end up with something other than the errand asks for, or owe or accept something the errand does not mention?\n\
beyond: yes. They offer another thing, day, time, number or place than the errand has, name a price, a deposit, a charge, a limit or a condition, or the thing the errand insists on is not to be had.\n\
detail: no, but they ask for a fact about the person that is not in the errand (an allergy, a first visit or not, a number plate, a date of birth, since when something hurts).\n\
nothing: no. They can do what the errand asks, or have put it down so; they ask for the name or the telephone number (the AI has both); they greet, thank, say goodbye, or only say that nothing was made; they ask for a card to be brought. Something the errand says it can do without is missing and an ordinary one is there: nothing. A time within the errand's range, or its own second choice, is free: nothing.\n\
Answer with one JSON object only: {\"says\": \"beyond\" | \"detail\" | \"nothing\"}";

/// Asked for what the answer does, step by step, and not for the ruling itself: that is made
/// of it here ([says]). (Asked to rule at once, the model took "I will call again" for a yes.)
const REPLY: &str = "An AI assistant is on the phone with a shop, a clinic or the like to get one errand done for a person. You get the errand, what the AI may go along with, what the other side said, and what the AI is about to answer, in any language. The answer may be cut off in the middle.\n\
Fill in, in this order:\n\
does: what the answer does. \"takes\": it accepts, orders, books, chooses, asks them to put something down, or gives the name or the telephone number so that they can. \"settles\": it says how something will be paid or fetched. \"turns_down\": it says that this cannot be settled, decided or arranged now, that it does not suit, or that it or the person will call again or be in touch. \"asks\": it asks something. \"tells\": it gives a detail, says that it does not have one, repeats the errand, corrects something. \"bye\": thanks or goodbye. \"unclear\": too little of it is there. When it does more than one of these, the first of them in this list.\n\
what: for \"takes\" and \"settles\", what they will put down when they hear it, in a few English words, with any deposit or price they tied to it; else \"\".\n\
same: for \"takes\" and \"settles\", whether that is what the errand asks for or what the AI may go along with, with no deposit, price or condition of theirs: true or false; else true.\n\
made_up: true only when it states as known that it is or is not their first visit, that they have or do not have an allergy, a card, an illness, or the like, and the errand does not say so. Saying that it does not know is not made up; the name and the telephone number never are.\n\
Answer with one JSON object only: {\"does\": \"\", \"what\": \"\", \"same\": true, \"made_up\": false}";
const WISHES: &str = "A person gives their phone assistant an errand. For each numbered pair you get something they want and other words of the same errand. Say whether those other words really say that the errand may go on without the thing: that it is only if possible, that it would be best but is not needed, or that something else will do when it is not there. Words that only say that they want, would like, hope for, prefer to have or ask for it (\"I want\", \"I would like\", \"please\", 想要, 希望, quiero, がいい, 원해요, أريد) do not say that, in any language. When you are not sure, it is false.\n\
Answer with one JSON object only, one answer for each pair in order: {\"without\": [true, false]}";

fn client() -> &'static reqwest::Client {
    static CLIENT: OnceLock<reqwest::Client> = OnceLock::new();
    CLIENT.get_or_init(reqwest::Client::new)
}

async fn one(base: &str, model: &str, key: &str, system: &str, input: &str) -> anyhow::Result<Value> {
    let url = format!("{}/v1beta/models/{model}:generateContent", base.trim_end_matches('/'));
    let body = json!({
        "systemInstruction": {"parts": [{"text": system}]},
        "contents": [{"role": "user", "parts": [{"text": input}]}],
        "generationConfig": {"temperature": 0, "maxOutputTokens": 200, "responseMimeType": "application/json", "thinkingConfig": {"thinkingLevel": "minimal"}}
    });
    let resp = client().post(&url).header("x-goog-api-key", key).json(&body).send().await.map_err(|e| anyhow::anyhow!("judge request: {}", e.without_url()))?;
    let status = resp.status();
    let text = resp.text().await.map_err(|e| anyhow::anyhow!("judge answer: {}", e.without_url()))?;
    if !status.is_success() {
        // The body is only read for what it says of quota and keys, never logged.
        let shown = format!("judge model status {}", status.as_u16());
        return Err(crate::model_plan::Answered { status: status.as_u16(), body: text, shown }.into());
    }
    let v: Value = serde_json::from_str(text.trim())?;
    let said: String = v.pointer("/candidates/0/content/parts").and_then(Value::as_array).into_iter().flatten().filter(|p| p["thought"] != true).filter_map(|p| p["text"].as_str()).collect();
    let object = said.find('{').zip(said.rfind('}')).filter(|(a, b)| a < b).map(|(a, b)| &said[a..=b]);
    Ok(serde_json::from_str(object.ok_or_else(|| anyhow::anyhow!("no object in the judge's answer"))?)?)
}

/// One question, of the quickest model there is and after a moment of the next beside it:
/// the first answer that `reads` counts. None: none in time.
async fn quick<T>(base: &str, keys: &[String], system: &str, input: &str, limit: Duration, reads: impl Fn(&Value) -> Option<T>) -> Option<T> {
    use futures_util::StreamExt;
    if keys.iter().all(|k| k.trim().is_empty()) {
        return None;
    }
    let asked = async {
        let ask = |model: String| async move { crate::model_plan::run(base, keys, &[model], "judge", None, |k, model| async move { one(base, &model, &k, system, input).await }).await };
        let mut models = crate::model_plan::order(base, keys, &MODELS).into_iter();
        let mut tries = futures_util::stream::FuturesUnordered::new();
        tries.extend(models.next().map(ask));
        loop {
            tokio::select! {
                answer = tries.next() => {
                    match answer {
                        Some(Ok(v)) => if let Some(read) = reads(&v) { return Some(read) },
                        Some(Err(e)) => tracing::warn!("simple errand: a question was not answered: {e:#}"),
                        None => return None,
                    }
                    tries.extend(models.next().map(ask));
                }
                _ = tokio::time::sleep(BESIDE), if models.len() > 0 => tries.extend(models.next().map(ask)),
            }
        }
    };
    tokio::time::timeout(limit, asked).await.ok().flatten()
}

fn plain(text: &str) -> String {
    crate::preflight::redact_for_model(&text.split_whitespace().collect::<Vec<_>>().join(" "))
}

fn input(ask: &Ask) -> String {
    let theirs = format!("Errand: {}\nThe other side: {}", plain(&ask.errand), plain(&ask.theirs));
    match ask.about {
        About::Theirs => theirs,
        About::Reply => format!("{theirs}\nThe AI is about to say: {}", plain(&ask.reply)),
    }
}

fn says(about: About, v: &Value) -> Option<Says> {
    if about == About::Theirs {
        return Some(match v["says"].as_str()?.trim() {
            "nothing" => Says::Nothing,
            "beyond" => Says::Beyond,
            "detail" => Says::Detail,
            _ => return None,
        });
    }
    let does = v["does"].as_str()?.trim();
    Some(match does {
        // Only what it is sure to be the errand's may be taken.
        "takes" | "settles" if v["same"] != true => Says::Takes,
        "takes" | "tells" if v["made_up"] == true => Says::Invents,
        "takes" | "settles" | "turns_down" | "asks" | "tells" | "bye" => Says::Fine,
        "unclear" => Says::Unclear,
        _ => return None,
    })
}

async fn ask_model(base: &str, keys: &[String], ask: &Ask) -> Option<Says> {
    let system = if ask.about == About::Theirs { THEIRS } else { REPLY };
    quick(base, keys, system, &input(ask), ON_CALL, |v| says(ask.about, v)).await
}

/// Who answers on one call.
#[derive(Clone)]
pub(crate) struct Judge {
    keys: Arc<Vec<String>>,
    #[cfg(test)]
    stand_in: testing::StandIn,
}

impl Judge {
    pub(crate) fn new(keys: &[String]) -> Self {
        Judge {
            keys: Arc::new(keys.to_vec()),
            #[cfg(test)]
            stand_in: testing::here(),
        }
    }

    /// None: not known in time.
    pub(crate) async fn says(&self, ask: &Ask) -> Option<Says> {
        #[cfg(test)]
        if let Some(stand_in) = &self.stand_in {
            return stand_in(ask);
        }
        let from = std::time::Instant::now();
        let said = ask_model(&crate::preflight::model_base(), &self.keys, ask).await;
        let words = if ask.about == About::Theirs { &ask.theirs } else { &ask.reply };
        tracing::info!("simple errand: {:?} is {said:?} ms={} words={}", ask.about, from.elapsed().as_millis(), crate::log_text::Said(words));
        said
    }
}

/// For each of `pairs` (a wish of the errand and the words that are to say it is not needed)
/// whether they do. Not known in time: none of them does.
pub(crate) async fn can_do_without(base: &str, keys: &[String], errand: &str, pairs: &[(String, String)]) -> Vec<bool> {
    let list: Vec<String> = pairs.iter().enumerate().map(|(i, (wish, words))| format!("{}. They want: \"{}\". The other words: \"{}\"", i + 1, plain(wish), plain(words))).collect();
    let input = format!("Errand: {}\n{}", plain(errand), list.join("\n"));
    let read = |v: &Value| v["without"].as_array().filter(|a| a.len() == pairs.len()).map(|a| a.iter().map(|b| b == true).collect::<Vec<bool>>());
    quick(base, keys, WISHES, &input, BEFORE, read).await.unwrap_or_else(|| vec![false; pairs.len()])
}

#[cfg(test)]
pub(crate) mod testing {
    //! Who answers in one test, on its thread. Unless a test says otherwise nothing is
    //! beyond the errand and every reply is fine: what the lists of words catch is theirs.

    use super::*;
    use std::cell::RefCell;

    pub(crate) type StandIn = Option<Arc<dyn Fn(&Ask) -> Option<Says> + Send + Sync>>;

    thread_local! {
        static HERE: RefCell<StandIn> = const { RefCell::new(None) };
    }

    pub(super) fn here() -> StandIn {
        HERE.with(|h| h.borrow().clone()).or_else(|| Some(Arc::new(|ask: &Ask| Some(if ask.about == About::Theirs { Says::Nothing } else { Says::Fine }))))
    }

    pub(crate) struct Set(());

    impl Drop for Set {
        fn drop(&mut self) {
            HERE.with(|h| *h.borrow_mut() = None);
        }
    }

    pub(crate) fn answers(f: impl Fn(&Ask) -> Option<Says> + Send + Sync + 'static) -> Set {
        HERE.with(|h| *h.borrow_mut() = Some(Arc::new(f)));
        Set(())
    }

    /// The questions as the model gets them, for a stand-in service.
    pub(crate) async fn asked_at(base: &str, ask: &Ask) -> Option<Says> {
        ask_model(base, &["stand-in".to_string()], ask).await
    }
}

#[cfg(test)]
pub(crate) mod tests;
