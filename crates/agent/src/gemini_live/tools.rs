// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

//! Live function declarations and the shell of one function answer.

use serde_json::{json, Value};

/// Which functions a Live setup declares.
pub(crate) struct ToolSet {
    pub appointments: bool,
    pub end_call: bool,
    /// `Some`: the errand package (`ask_owner`), which replaces the others.
    pub errand_as_owner: Option<bool>,
    /// The errand's checklist items: `ask_owner` takes one, and `note_item`
    /// comes with it when `non_blocking`.
    pub errand_items: Option<crate::errands::ToolItems>,
    /// A universal errand: `ask_owner` told what it is for, and `check_proposal`
    /// ([crate::errands::universal_tool_declarations]). It has no checklist.
    pub errand_universal: bool,
}

/// The setup's `tools` value, or none when nothing is declared.
///
/// Appointments and end_call share one array, in the order
/// `check_availability`, `propose_appointment`, `end_call`. An errand is its
/// own package. `non_blocking` marks propose_appointment and end_call
/// `NON_BLOCKING`, and declares an errand's `note_item`. `explicit_blocking`
/// marks the ones the model waits for `BLOCKING`.
pub(crate) fn declare(set: ToolSet, non_blocking: bool, explicit_blocking: bool) -> Option<Value> {
    if let Some(as_owner) = set.errand_as_owner {
        return Some(match set.errand_items.as_ref() {
            Some(items) => crate::errands::tool_declarations_with(explicit_blocking, non_blocking, as_owner, Some(items)),
            None if set.errand_universal => crate::errands::universal_tool_declarations(explicit_blocking, as_owner),
            None => crate::errands::tool_declarations(explicit_blocking, as_owner),
        });
    }
    if !set.appointments && !set.end_call {
        return None;
    }
    if set.appointments {
        let mut tools = crate::appointments::tool_declarations(non_blocking, explicit_blocking);
        if set.end_call {
            if let Some(fns) = tools.pointer_mut("/0/functionDeclarations").and_then(Value::as_array_mut) {
                fns.retain(|f| f.get("name").and_then(Value::as_str) != Some(crate::end_call::NAME));
                fns.push(crate::end_call::declaration(non_blocking, explicit_blocking));
            }
        }
        return Some(tools);
    }
    Some(json!([{ "functionDeclarations": [crate::end_call::declaration(non_blocking, explicit_blocking)] }]))
}

/// One function answer. `scheduling` sits beside `response` (inside it the API
/// ignores it and the model speaks anyway). None omits the field.
pub(crate) fn function_response(id: &str, name: &str, response: Value, scheduling: Option<&'static str>) -> Value {
    let mut item = json!({ "id": id, "name": name, "response": response });
    if let Some(s) = scheduling {
        item["scheduling"] = json!(s);
    }
    json!({
        "toolResponse": {
            "functionResponses": [item]
        }
    })
}

/// Sets `generationConfig.thinkingConfig` to `level`, or removes it when
/// `level` is none. A setup with no generationConfig object is left as it is.
pub(super) fn set_thinking(setup: &mut Value, level: Option<&'static str>) {
    let Some(gc) = setup.pointer_mut("/setup/generationConfig").and_then(Value::as_object_mut) else {
        return;
    };
    match level {
        Some(level) => {
            gc.insert("thinkingConfig".into(), json!({ "thinkingLevel": level }));
        }
        None => {
            gc.remove("thinkingConfig");
        }
    }
}
