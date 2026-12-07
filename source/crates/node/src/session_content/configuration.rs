//! Source-qualified configuration facts. ACP reports win; native records fill
//! missing fields only, and retain their recorded provenance.
use super::{ContentSource, NativeTranscript, Provider, ReadBinding};
use crate::adaptor::transcript_page::FileVersion;
use khor_acp::Settings;
use khor_core::DeviceId;
use serde::Deserialize;
use serde_json::{Value, json};
use std::{
    collections::HashMap,
    fs::File,
    io::{Read, Seek, SeekFrom},
    path::Path,
    sync::{LazyLock, Mutex},
};

const TAIL_BYTES: u64 = 16 * 1024 * 1024;
const CONFIG_BYTES: usize = 32 * 1024;
static CACHE: LazyLock<Mutex<HashMap<String, Cached>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));
#[derive(Clone, Default)]
struct Facts {
    model: Option<String>,
    mode: Option<String>,
    effort: Option<String>,
    acp: Settings,
}
struct Cached {
    version: FileVersion,
    complete: u64,
    anchor: Vec<u8>,
    facts: Facts,
}
fn text(value: Option<&str>) -> Option<String> {
    value
        .map(str::trim)
        .filter(|v| !v.is_empty() && v.len() <= 1024 && *v != "<synthetic>")
        .map(str::to_owned)
}
#[derive(Deserialize)]
struct Record {
    #[serde(rename = "type")]
    kind: Option<String>,
    #[serde(rename = "sessionId")]
    session: Option<String>,
    #[serde(rename = "isSidechain", default)]
    sidechain: bool,
    #[serde(rename = "permissionMode")]
    permission: Option<String>,
    payload: Option<Context>,
    message: Option<Message>,
}
#[derive(Deserialize)]
struct Message {
    model: Option<String>,
}
#[derive(Deserialize)]
struct Context {
    thread_id: Option<String>,
    model: Option<String>,
    effort: Option<String>,
    reasoning_effort: Option<String>,
    approval_policy: Option<Value>,
    sandbox_policy: Option<Value>,
}
impl Facts {
    fn record(&mut self, provider: Option<Provider>, native: &str, line: &[u8]) {
        if provider.is_none() {
            if line.len() > CONFIG_BYTES
                || ![
                    b"config_option_update".as_slice(),
                    b"current_mode_update",
                    b"session_info_update",
                    b"current_model_update",
                ]
                .iter()
                .any(|key| line.windows(key.len()).any(|part| part == *key))
            {
                return;
            }
            if let Ok(record) = serde_json::from_slice::<Value>(line) {
                if record["kind"] == "update" && record["notification"]["sessionId"] == native {
                    self.acp.observe(&record["notification"]["update"]);
                }
            }
            return;
        }
        let Ok(record) = serde_json::from_slice::<Record>(line) else {
            return;
        };
        if record.sidechain || record.session.as_deref().is_some_and(|id| id != native) {
            return;
        }
        match provider {
            Some(Provider::Claude) => {
                if record.kind.as_deref() == Some("assistant") {
                    if let Some(model) =
                        text(record.message.as_ref().and_then(|m| m.model.as_deref()))
                    {
                        self.model = Some(model)
                    }
                }
                if matches!(record.kind.as_deref(), Some("user" | "system")) {
                    if let Some(mode) = text(record.permission.as_deref()) {
                        self.mode = Some(mode)
                    }
                }
            }
            Some(Provider::Codex) if record.kind.as_deref() == Some("turn_context") => {
                let Some(context) = record.payload else {
                    return;
                };
                if context.thread_id.as_deref().is_some_and(|id| id != native) {
                    return;
                }
                if let Some(model) = text(context.model.as_deref()) {
                    self.model = Some(model)
                }
                if let Some(effort) = text(
                    context
                        .effort
                        .as_deref()
                        .or(context.reasoning_effort.as_deref()),
                ) {
                    self.effort = Some(effort)
                }
                if let (Some(approval), Some(sandbox)) = (
                    context
                        .approval_policy
                        .as_ref()
                        .and_then(|v| text(v.as_str().or(v["type"].as_str()))),
                    context
                        .sandbox_policy
                        .as_ref()
                        .and_then(|v| text(v["type"].as_str())),
                ) {
                    self.mode = Some(match (approval.as_str(), sandbox.as_str()) {
                        ("never", "danger-full-access") => "full-access".into(),
                        (_, "read-only") => "read-only".into(),
                        ("on-request", "workspace-write") => "workspace-write".into(),
                        _ => format!("{approval} / {sandbox}"),
                    });
                }
            }
            _ => {}
        }
    }
}

fn scan(mut file: File, key: String, provider: Option<Provider>, native: &str) -> Option<Facts> {
    let version = FileVersion::of(&file).ok()?;
    // The same bounded cache also serializes cold tail parsing. It never holds
    // a provider's writer lock and never parses image/text bodies into Values.
    let mut cache = CACHE.lock().ok()?;
    if let Some(saved) = cache.get(&key).filter(|saved| saved.version == version) {
        return Some(saved.facts.clone());
    }
    let previous = cache.get(&key).filter(|saved| {
        saved.version.file == version.file
            && version.len > saved.version.len
            && version.len.saturating_sub(saved.complete) <= TAIL_BYTES
    });
    let append = previous.is_some_and(|saved| {
        let mut anchor = vec![0; saved.anchor.len()];
        file.seek(SeekFrom::Start(
            saved.complete.saturating_sub(anchor.len() as u64),
        ))
        .is_ok()
            && file.read_exact(&mut anchor).is_ok()
            && anchor == saved.anchor
    });
    let mut facts = if append {
        previous?.facts.clone()
    } else {
        Facts::default()
    };
    let start = if append {
        previous?.complete
    } else {
        version.len.saturating_sub(TAIL_BYTES)
    };
    let mut preceding = [b'\n'];
    if !append && start > 0 {
        file.seek(SeekFrom::Start(start - 1)).ok()?;
        file.read_exact(&mut preceding).ok()?;
    }
    file.seek(SeekFrom::Start(start)).ok()?;
    let mut bytes = Vec::new();
    file.by_ref()
        .take(version.len - start)
        .read_to_end(&mut bytes)
        .ok()?;
    let first = if !append && start > 0 && preceding[0] != b'\n' {
        bytes
            .iter()
            .position(|b| *b == b'\n')
            .map(|at| at + 1)
            .unwrap_or(bytes.len())
    } else {
        0
    };
    let mut complete = start + first as u64;
    for line in bytes[first..].split_inclusive(|b| *b == b'\n') {
        if line.last() != Some(&b'\n') {
            break;
        }
        facts.record(provider, native, line);
        complete += line.len() as u64;
    }
    let represented = (complete - start) as usize;
    let anchor = if represented >= 128 {
        bytes.get(represented - 128..represented)?.to_vec()
    } else {
        let mut anchor = if append {
            previous?.anchor.clone()
        } else {
            Vec::new()
        };
        anchor.extend_from_slice(bytes.get(..represented)?);
        anchor.drain(..anchor.len().saturating_sub(128));
        anchor
    };
    if cache.len() >= 32 && !cache.contains_key(&key) {
        cache.clear()
    }
    cache.insert(
        key,
        Cached {
            version,
            complete,
            anchor,
            facts: facts.clone(),
        },
    );
    Some(facts)
}
fn option(settings: &Value, category: &str, id: &str) -> Option<String> {
    settings["options"].as_array()?.iter().find_map(|o| {
        (o["category"] == category || o.get("category").is_none_or(Value::is_null) && o["id"] == id)
            .then(|| text(o["currentValue"].as_str()))
            .flatten()
    })
}
fn merge(acp: Settings, recorded: Facts) -> Option<Value> {
    let mut settings = acp.snapshot();
    let mut sources = serde_json::Map::new();
    if option(&settings, "model", "model")
        .or_else(|| text(settings["model"].as_str()))
        .is_some()
    {
        sources.insert("model".into(), json!("acp"));
    } else if let Some(model) = recorded.model {
        settings["model"] = json!(model);
        sources.insert("model".into(), json!("recorded"));
    }
    if option(&settings, "mode", "mode")
        .or_else(|| text(settings["modes"]["currentModeId"].as_str()))
        .is_some()
    {
        sources.insert("mode".into(), json!("acp"));
    } else if let Some(mode) = recorded.mode {
        settings["modes"] =
            json!({"currentModeId":mode,"availableModes":[{"id":mode,"name":mode}]});
        sources.insert("mode".into(), json!("recorded"));
    }
    if option(&settings, "thought_level", "reasoning_effort").is_some() {
        sources.insert("thought_level".into(), json!("acp"));
    } else if let Some(effort) = recorded.effort {
        settings["options"].as_array_mut()?.push(json!({"id":"recorded-reasoning","category":"thought_level","name":"Reasoning","type":"select","currentValue":effort,"options":[{"value":effort,"name":effort}]}));
        sources.insert("thought_level".into(), json!("recorded"));
    }
    if sources.is_empty() {
        return None;
    }
    let value = json!({"settings":settings,"sources":sources});
    (serde_json::to_vec(&value).ok()?.len() <= CONFIG_BYTES).then_some(value)
}

pub(super) fn read(
    root: &Path,
    home: DeviceId,
    source: &ContentSource,
    key: &str,
) -> Option<Value> {
    let (_, agent, native) = source.observation_identity();
    let (file, _) = source.open().ok()?;
    let (mut acp, mut recorded) = match source {
        ContentSource::Native(native_source) => (
            Settings::default(),
            scan(
                file,
                format!("{root:?}:{key}"),
                Some(native_source.provider),
                native,
            )?,
        ),
        _ => (
            scan(file, format!("{root:?}:{key}"), None, native)?.acp,
            Facts::default(),
        ),
    };
    if let ContentSource::Observed(journal) = source {
        if let Some((settings, provider)) =
            crate::observation_read::configuration(root, journal.identity(), journal.generation())
        {
            if let Some(settings) = settings {
                acp = Settings::from_snapshot(&settings).ok()?
            }
            if let Some(provider) = provider {
                if let Ok(Some(native_source)) = NativeTranscript::resolve(
                    root,
                    provider,
                    &crate::live::clean_leaf(native),
                    Some(native),
                ) {
                    recorded = scan(
                        native_source.open().ok()?.0,
                        format!("{root:?}:{home:?}:{agent}:{native}:recorded"),
                        Some(provider),
                        native,
                    )?;
                }
            }
        }
    }
    merge(acp, recorded)
}

/// Local, exact-binding entry for the private Lab helper as well as callers
/// already holding a content capability. This cannot resolve another home.
pub fn read_bound_configuration(
    root: &Path,
    home: DeviceId,
    binding: &ReadBinding,
) -> Result<Option<Value>, String> {
    let source = binding
        .resolve_exact(root, home)
        .map_err(|_| "Configuration source is unavailable".to_owned())?;
    Ok(source
        .as_ref()
        .and_then(|source| read(root, home, source, &binding.source_id())))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn recorded_fields_are_qualified_and_acp_wins_per_field() {
        let mut recorded = Facts::default();
        recorded.record(
            Some(Provider::Claude),
            "native",
            br#"{"type":"assistant","sessionId":"other","message":{"model":"foreign"}}"#,
        );
        assert!(recorded.model.is_none());
        recorded.record(
            Some(Provider::Claude),
            "native",
            br#"{"type":"assistant","sessionId":"native","message":{"model":"recorded-model"}}"#,
        );
        recorded.record(
            Some(Provider::Claude),
            "native",
            br#"{"type":"user","sessionId":"native","permissionMode":"auto"}"#,
        );
        let acp = Settings::from_response(&json!({"_meta":{"modelId":"live-model"}})).unwrap();
        let result = merge(acp, recorded).unwrap();
        assert_eq!(result["settings"]["model"], "live-model");
        assert_eq!(result["sources"]["model"], "acp");
        assert_eq!(result["settings"]["modes"]["currentModeId"], "auto");
        assert_eq!(result["sources"]["mode"], "recorded");
    }
    #[test]
    fn synthetic_models_and_tool_text_do_not_report_configuration() {
        let mut facts = Facts::default();
        facts.record(
            Some(Provider::Claude),
            "native",
            br#"{"type":"assistant","message":{"model":"<synthetic>"}}"#,
        );
        facts.record(
            Some(Provider::Codex),
            "native",
            br#"{"type":"event_msg","payload":{"model":"fake"}}"#,
        );
        assert!(merge(Settings::default(), facts).is_none());
    }
    #[test]
    fn cached_configuration_follows_complete_appends_and_resets_on_truncation() {
        use std::io::Write;
        let mut file = tempfile::tempfile().unwrap();
        file.write_all(b"{\"type\":\"assistant\",\"message\":{\"model\":\"first\"}}\n")
            .unwrap();
        let key = format!("configuration-test-{:?}", FileVersion::of(&file).unwrap());
        assert_eq!(
            scan(
                file.try_clone().unwrap(),
                key.clone(),
                Some(Provider::Claude),
                "native"
            )
            .unwrap()
            .model
            .as_deref(),
            Some("first")
        );
        file.write_all(b"{\"type\":\"assistant\",\"message\":{\"model\":\"second\"}}")
            .unwrap();
        assert_eq!(
            scan(
                file.try_clone().unwrap(),
                key.clone(),
                Some(Provider::Claude),
                "native"
            )
            .unwrap()
            .model
            .as_deref(),
            Some("first"),
            "a writer's partial record is not published"
        );
        file.write_all(b"\n").unwrap();
        assert_eq!(
            scan(
                file.try_clone().unwrap(),
                key.clone(),
                Some(Provider::Claude),
                "native"
            )
            .unwrap()
            .model
            .as_deref(),
            Some("second")
        );
        file.set_len(0).unwrap();
        file.rewind().unwrap();
        file.write_all(b"{}\n").unwrap();
        assert!(
            scan(file, key, Some(Provider::Claude), "native")
                .unwrap()
                .model
                .is_none()
        );
    }
    #[test]
    fn acp_journal_updates_do_not_borrow_another_sessions_configuration() {
        let mut facts = Facts::default();
        facts.record(None,"native",br#"{"kind":"update","notification":{"sessionId":"foreign","update":{"sessionUpdate":"session_info_update","_meta":{"modelId":"foreign"}}}}"#);
        assert!(facts.acp.model.is_none());
        facts.record(None,"native",br#"{"kind":"update","notification":{"sessionId":"native","update":{"sessionUpdate":"session_info_update","_meta":{"modelId":"reported"}}}}"#);
        assert_eq!(facts.acp.model.as_deref(), Some("reported"));
    }
    #[test]
    fn a_partial_append_keeps_the_prefix_identity_check() {
        use std::io::Write;
        let mut file = tempfile::tempfile().unwrap();
        file.write_all(b"{\"type\":\"assistant\",\"message\":{\"model\":\"first\"}}\n")
            .unwrap();
        let key = format!("configuration-prefix-{:?}", FileVersion::of(&file).unwrap());
        scan(
            file.try_clone().unwrap(),
            key.clone(),
            Some(Provider::Claude),
            "native",
        )
        .unwrap();
        file.write_all(b"{\"type\":\"user\",\"permissionMode\":\"auto\"}")
            .unwrap();
        scan(
            file.try_clone().unwrap(),
            key.clone(),
            Some(Provider::Claude),
            "native",
        )
        .unwrap();
        file.rewind().unwrap();
        file.write_all(b"{\"type\":\"assistant\",\"message\":{\"xodel\":\"first\"}}\n")
            .unwrap();
        file.seek(SeekFrom::End(0)).unwrap();
        file.write_all(b"\n").unwrap();
        let result = scan(file, key, Some(Provider::Claude), "native").unwrap();
        assert!(
            result.model.is_none(),
            "rewritten configuration does not survive via an old cache"
        );
        assert_eq!(result.mode.as_deref(), Some("auto"));
    }
}
