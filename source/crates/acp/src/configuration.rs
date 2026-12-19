//! Session configuration reported by ACP, independent of UI and machine defaults.
use super::{model_in, Refusal, Settings};
use serde_json::Value;

fn model_option(
    options: &[agent_client_protocol::schema::v1::SessionConfigOption],
) -> Option<String> {
    let values = serde_json::to_value(options).ok()?;
    values.as_array()?.iter().find_map(|option| {
        let model = option["category"] == "model"
            || option.get("category").is_none_or(Value::is_null) && option["id"] == "model";
        model.then(|| text(&option["currentValue"])).flatten()
    })
}
fn text(value: &Value) -> Option<String> {
    value
        .as_str()
        .map(str::trim)
        .filter(|v| !v.is_empty())
        .map(str::to_owned)
}

impl Settings {
    pub fn snapshot(&self) -> Value {
        serde_json::json!({"model":self.model,"modes":self.modes,"options":self.options})
    }
    pub fn from_snapshot(snapshot: &Value) -> Result<Self, Refusal> {
        Self::from_response(
            &serde_json::json!({"configOptions":snapshot["options"],"modes":snapshot["modes"],"_meta":{"modelId":snapshot["model"]}}),
        )
    }
    pub fn merge_response(&mut self, response: &Value) -> Result<(), Refusal> {
        let parsed = Self::from_response(response)?;
        if response.get("modes").is_some() {
            self.modes = parsed.modes;
        }
        if response.get("configOptions").is_some() {
            let had_model = model_option(&self.options).is_some();
            self.options = parsed.options;
            if parsed.model.is_some() || had_model {
                self.model = parsed.model;
            }
        } else if response.get("models").is_some()
            || response
                .get("_meta")
                .is_some_and(|meta| meta.get(super::MODEL_META).is_some())
        {
            self.model = parsed.model;
        }
        Ok(())
    }
    /// All opening roads use the same response. Config options take priority;
    /// the legacy model selector and Khor's older modelId metadata are fallbacks.
    pub fn from_response(response: &Value) -> Result<Self, Refusal> {
        let read = |key: &str| response.get(key).filter(|v| !v.is_null()).cloned();
        let options: Vec<super::SessionConfigOption> = read("configOptions")
            .map(serde_json::from_value)
            .transpose()
            .map_err(|e| Refusal::Wont(format!("Invalid ACP config options: {e}")))?
            .unwrap_or_default();
        Ok(Self {
            model: model_option(&options)
                .or_else(|| text(&response["models"]["currentModelId"]))
                .or_else(|| model_in(response.get("_meta").and_then(Value::as_object))),
            modes: read("modes")
                .map(serde_json::from_value)
                .transpose()
                .map_err(|e| Refusal::Wont(format!("Invalid ACP modes: {e}")))?,
            options,
        })
    }

    /// Absorb one notification for the already-qualified session. Config lists
    /// replace atomically; no settings RPC or provider launch occurs here.
    pub fn observe(&mut self, update: &Value) -> bool {
        match update["sessionUpdate"].as_str() {
            Some("config_option_update") => {
                let Some(value) = update.get("configOptions") else {
                    return false;
                };
                let Ok(options) = serde_json::from_value(value.clone()) else {
                    return false;
                };
                let prior_model = model_option(&self.options);
                self.options = options;
                if let Some(model) = model_option(&self.options) {
                    self.model = Some(model)
                } else if prior_model.is_some() {
                    self.model = None
                }
                true
            }
            Some("current_mode_update") => {
                let Some(mode) = text(&update["currentModeId"]) else {
                    return false;
                };
                if let Some(modes) = &mut self.modes {
                    modes.current_mode_id = super::SessionModeId::new(mode);
                } else {
                    self.modes = serde_json::from_value(
                        serde_json::json!({"currentModeId":mode,"availableModes":[]}),
                    )
                    .ok();
                }
                true
            }
            Some("session_info_update") => {
                let Some(model) = model_in(update.get("_meta").and_then(Value::as_object)) else {
                    return false;
                };
                if self.model.as_deref() == Some(model.as_str()) {
                    return false;
                }
                self.model = Some(model);
                true
            }
            Some("current_model_update") => {
                let Some(model) = text(&update["currentModelId"]) else {
                    return false;
                };
                self.model = Some(model);
                true
            }
            _ => false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn session_reported_models_win_and_unknowns_stay_unknown() {
        let value = json!({"configOptions":[{"id":"provider-model","category":"model","name":"Model","type":"select","currentValue":"native-model","options":[{"value":"native-model","name":"Native"}]}],"models":{"currentModelId":"legacy"},"_meta":{"modelId":"metadata"}});
        let mut settings = Settings::from_response(&value).unwrap();
        assert_eq!(settings.model.as_deref(), Some("native-model"));
        assert!(
            settings.observe(&json!({"sessionUpdate":"config_option_update","configOptions":[]}))
        );
        assert!(
            settings.model.is_none(),
            "an explicitly removed model is not a stale default"
        );
        assert_eq!(
            Settings::from_response(&json!({"models":{"currentModelId":"legacy"}}))
                .unwrap()
                .model
                .as_deref(),
            Some("legacy")
        );
        assert_eq!(
            Settings::from_response(&json!({"_meta":{"modelId":"metadata"}}))
                .unwrap()
                .model
                .as_deref(),
            Some("metadata")
        );
        assert!(Settings::from_response(&json!({})).unwrap().model.is_none());
    }
    #[test]
    fn mode_updates_do_not_need_an_initial_choice_list() {
        let mut settings = Settings::default();
        assert!(settings.observe(
            &json!({"sessionUpdate":"current_mode_update","currentModeId":"custom-mode"})
        ));
        assert_eq!(
            settings.modes.unwrap().current_mode_id.to_string(),
            "custom-mode"
        );
    }
}
