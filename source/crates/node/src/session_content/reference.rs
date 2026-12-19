//! Read selectors carry content home and exact identity, never metadata ownership.
use khor_core::{DeviceId, ObservationNamespace, ObservationRef, Session, SessionId};
use serde::{Deserialize, Serialize};

const VERSION: u8 = 1;
pub const METADATA_BYTES: usize = 16 * 1024;
const ID_BYTES: usize = 4096;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ContentReference {
    pub home: DeviceId,
    pub namespace: ObservationNamespace,
    pub agent: String,
    pub native_id: String,
}
impl ContentReference {
    pub fn body_projection(&self, scaffold: &str) -> Result<super::BodyProjection, String> {
        if scaffold.len() > 64 * 1024 {
            return Err("history projection scaffold exceeds its byte budget".into());
        }
        let parser = self.parser()?;
        // Vendor readers consume JSONL. Compact one validated scaffold before
        // passing it to that exact reader; pretty caller whitespace is not a
        // second transcript record, and malformed input cannot claim coverage.
        let mut transforms = Vec::new();
        let (compact, replay_metadata) = {
            let Ok(value) = serde_json::from_str::<serde_json::Value>(scaffold) else {
                return Ok(super::BodyProjection {
                    entries: Vec::new(),
                    transforms: Vec::new(),
                    complete: false,
                });
            };
            let codex_rollout = self.namespace == ObservationNamespace::Native
                && super::Provider::of(Some(&self.agent)) == Some(super::Provider::Codex);
            if codex_rollout
                && let Some((pointer, parsed)) = crate::adaptor::codex::scaffold_json_input(&value)
            {
                transforms.push(super::BodyTransform::JsonString { pointer, parsed });
            }
            (
                serde_json::to_string(&value).map_err(|error| error.to_string())?,
                codex_rollout && crate::adaptor::codex::is_replay_metadata(&value),
            )
        };
        let events = parser(&compact);
        let mut entries = Vec::new();
        let mut complete = replay_metadata || !events.is_empty();
        for (index, event) in events.into_iter().enumerate() {
            use super::{ContentEvent, ProjectedBody};
            match event {
                ContentEvent::Native(crate::adaptor::claude::Utterance::Diagnostic {
                    severity,
                    text,
                }) => {
                    entries.push((index, ProjectedBody::Diagnostic { severity, text }, true));
                }
                ContentEvent::Native(utterance) => {
                    let (update, policy) = crate::cagent::replayed_scaffold(utterance);
                    if let Some(policy) = policy {
                        transforms.push(super::BodyTransform::ToolOutput {
                            item: index,
                            max_bytes: policy.max_bytes,
                            suffix: policy.suffix,
                        });
                    }
                    if let Some(update) = update {
                        entries.push((
                            index,
                            ProjectedBody::Note(serde_json::json!({ "update": update })),
                            true,
                        ));
                    } else {
                        complete = false;
                    }
                }
                ContentEvent::Update {
                    update,
                    starts_message,
                } => {
                    // The preview also works without an activity index.
                    if !super::journal::is_control_update(&update) {
                        entries.push((index, ProjectedBody::Note(update), starts_message));
                    }
                }
                ContentEvent::LocalUserEcho
                | ContentEvent::LiveOnlyNotice
                | ContentEvent::Turn { .. } => {}
                // A scaffold cannot elevate an origin, gap or arbitrary raw
                // record into a trusted system fact on the viewing client.
                ContentEvent::Reference
                | ContentEvent::PromptOrigin { .. }
                | ContentEvent::CaptureGap { .. } => complete = false,
            }
        }
        Ok(super::BodyProjection {
            entries,
            transforms,
            complete,
        })
    }
    pub fn observed(reference: &ObservationRef) -> Self {
        Self {
            home: reference.home,
            namespace: reference.namespace,
            agent: reference.agent.clone(),
            native_id: reference.native_id.clone(),
        }
    }
    pub fn validate(&self) -> Result<(), String> {
        identifier(&self.agent)?;
        identifier(&self.native_id)?;
        if self.namespace == ObservationNamespace::Native
            && super::Provider::of(Some(&self.agent)).is_none()
        {
            return Err("unknown native content provider".into());
        }
        encode(self).map(|_| ())
    }
    pub(crate) fn parser(&self) -> Result<fn(&str) -> Vec<super::ContentEvent>, String> {
        self.validate()?;
        match self.namespace {
            ObservationNamespace::Native => super::Provider::of(Some(&self.agent))
                .map(super::Provider::content_parser)
                .ok_or_else(|| "unknown native content provider".into()),
            ObservationNamespace::Acp => Ok(super::journal::parse_record),
        }
    }
    pub(crate) fn resolve(
        &self,
        root: &std::path::Path,
        actual_home: DeviceId,
    ) -> Result<Option<super::ContentSource>, super::Unavailable> {
        use super::{ContentSource, NativeTranscript, Provider, Unavailable, journal};
        self.validate().map_err(|_| Unavailable::Unreadable)?;
        if self.home != actual_home {
            return Err(Unavailable::RemoteNotConnected);
        }
        match self.namespace {
            ObservationNamespace::Native => {
                let provider = Provider::of(Some(&self.agent)).ok_or(Unavailable::NoSource)?;
                NativeTranscript::resolve(
                    root,
                    provider,
                    &crate::live::clean_leaf(&self.native_id),
                    Some(&self.native_id),
                )
                .map(|source| source.map(ContentSource::Native))
            }
            ObservationNamespace::Acp => journal::Source::find(
                root,
                journal::Identity {
                    home: self.home,
                    agent: self.agent.clone(),
                    native_id: self.native_id.clone(),
                },
            )
            .and_then(|source| match source {
                Some(source) => Ok(Some(ContentSource::Journal(source))),
                None => journal::Source::find(
                    &crate::observation_read::cache_root(root),
                    journal::Identity {
                        home: self.home,
                        agent: self.agent.clone(),
                        native_id: self.native_id.clone(),
                    },
                )
                .map(|source| source.map(ContentSource::Observed)),
            })
            .map_err(|_| Unavailable::Unreadable),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "at", rename_all = "snake_case", deny_unknown_fields)]
enum Target {
    Home { home: DeviceId },
    Reference { reference: ContentReference },
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ContentLocator {
    version: u8,
    view: SessionId,
    target: Target,
}
impl ContentLocator {
    pub fn of(session: &Session) -> Result<Self, String> {
        let target = match &session.observation {
            Some(reference) => {
                if reference.home != session.home {
                    return Err(
                        "session home differs from its canonical observation reference".into(),
                    );
                }
                Target::Reference {
                    reference: ContentReference::observed(reference),
                }
            }
            None if session.kind.0 == khor_core::kind::OBSERVE => {
                return Err("observation has no canonical content reference".into());
            }
            None => Target::Home { home: session.home },
        };
        let locator = Self {
            version: VERSION,
            view: session.id.clone(),
            target,
        };
        locator.validate()?;
        Ok(locator)
    }
    pub fn observed(view: SessionId, reference: &ObservationRef) -> Result<Self, String> {
        let locator = Self {
            version: VERSION,
            view,
            target: Target::Reference {
                reference: ContentReference::observed(reference),
            },
        };
        locator.validate()?;
        Ok(locator)
    }
    pub fn decode(encoded: &str, view: &SessionId) -> Result<Self, String> {
        let locator: Self = decode(encoded)?;
        locator.validate()?;
        if &locator.view != view {
            return Err("content locator belongs to another view".into());
        }
        Ok(locator)
    }
    pub fn encode(&self) -> Result<String, String> {
        self.validate()?;
        encode(self)
    }
    pub fn home(&self) -> DeviceId {
        match &self.target {
            Target::Home { home } => *home,
            Target::Reference { reference } => reference.home,
        }
    }
    pub(crate) fn reference(&self) -> Option<&ContentReference> {
        match &self.target {
            Target::Reference { reference } => Some(reference),
            Target::Home { .. } => None,
        }
    }
    pub(crate) fn view(&self) -> &SessionId {
        &self.view
    }
    fn validate(&self) -> Result<(), String> {
        version(self.version)?;
        identifier(&self.view.0)?;
        if let Some(reference) = self.reference() {
            reference.validate()?;
        }
        encode(self).map(|_| ())
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ReadBinding {
    version: u8,
    view: SessionId,
    reference: ContentReference,
    /// Opaque selector for one published ACP base, never part of the provider's
    /// native ID. Absence keeps pre-change bindings on legacy current/.
    #[serde(default)]
    journal_generation: Option<String>,
    #[serde(default)]
    observed_cache: bool,
}

// Compact MessagePack encodes structs by position. On a first observation
// there may be no generation yet. Emit nil in slot four before writing the
// cache flag in slot five. Keep older three/four-slot bindings and JSON intact.
impl Serialize for ReadBinding {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        use serde::ser::SerializeStruct;
        let generation = self.journal_generation.is_some()
            || (self.observed_cache && !serializer.is_human_readable());
        let fields = 3 + usize::from(generation) + usize::from(self.observed_cache);
        let mut out = serializer.serialize_struct("ReadBinding", fields)?;
        out.serialize_field("version", &self.version)?;
        out.serialize_field("view", &self.view)?;
        out.serialize_field("reference", &self.reference)?;
        if generation {
            out.serialize_field("journal_generation", &self.journal_generation)?;
        }
        if self.observed_cache {
            out.serialize_field("observed_cache", &self.observed_cache)?;
        }
        out.end()
    }
}

impl ReadBinding {
    pub fn new(view: SessionId, reference: ContentReference) -> Result<Self, String> {
        let binding = Self {
            version: VERSION,
            view,
            reference,
            journal_generation: None,
            observed_cache: false,
        };
        binding.validate()?;
        Ok(binding)
    }
    pub(crate) fn with_journal_generation(
        mut self,
        generation: Option<&str>,
    ) -> Result<Self, String> {
        self.journal_generation = generation.map(str::to_owned);
        self.version = if generation.is_some() { 2 } else { VERSION };
        self.validate()?;
        Ok(self)
    }
    pub(crate) fn resolve_exact(
        &self,
        root: &std::path::Path,
        home: DeviceId,
    ) -> Result<Option<super::ContentSource>, super::Unavailable> {
        self.validate()
            .map_err(|_| super::Unavailable::Unreadable)?;
        if self.reference.home != home {
            return Err(super::Unavailable::RemoteNotConnected);
        }
        if self.reference.namespace == ObservationNamespace::Acp {
            let cache_root = crate::observation_read::cache_root(root);
            let source_root = if self.observed_cache {
                cache_root.as_path()
            } else {
                root
            };
            return super::journal::Source::find_generation(
                source_root,
                super::journal::Identity {
                    home,
                    agent: self.reference.agent.clone(),
                    native_id: self.reference.native_id.clone(),
                },
                self.journal_generation.as_deref(),
            )
            .map(|source| {
                source.map(|source| {
                    if self.observed_cache {
                        super::ContentSource::Observed(source)
                    } else {
                        super::ContentSource::Journal(source)
                    }
                })
            })
            .map_err(|_| super::Unavailable::Unreadable);
        }
        self.reference.resolve(root, home)
    }
    pub fn decode(encoded: &str, view: &SessionId) -> Result<Self, String> {
        let binding: Self = decode(encoded)?;
        binding.validate()?;
        if &binding.view != view {
            return Err("content binding belongs to another view".into());
        }
        Ok(binding)
    }
    pub fn encode(&self) -> Result<String, String> {
        self.validate()?;
        encode(self)
    }
    pub fn home(&self) -> DeviceId {
        self.reference.home
    }
    pub fn reference(&self) -> &ContentReference {
        &self.reference
    }
    pub fn view(&self) -> &SessionId {
        &self.view
    }
    pub fn source_id(&self) -> String {
        if self.observed_cache {
            let bytes = serde_json::to_vec(&(
                3u8,
                "observation",
                &self.view,
                &self.reference,
                &self.journal_generation,
            ))
            .expect("validated observation identity serializes");
            return format!("content:3:{}", blake3::hash(&bytes).to_hex());
        }
        if let Some(generation) = &self.journal_generation {
            let bytes =
                serde_json::to_vec(&(2u8, "content", &self.view, &self.reference, generation))
                    .expect("validated content generation serializes");
            return format!("content:2:{}", blake3::hash(&bytes).to_hex());
        }
        let bytes = serde_json::to_vec(&(VERSION, "content", &self.view, &self.reference))
            .expect("validated content identity serializes");
        format!("content:1:{}", blake3::hash(&bytes).to_hex())
    }
    pub fn refreshes_observation(&self) -> bool {
        self.observed_cache
    }
    pub fn validate(&self) -> Result<(), String> {
        if self.observed_cache {
            if self.version != 3 || self.reference.namespace != ObservationNamespace::Acp {
                return Err("unsupported observation-cache binding".into());
            }
            if let Some(generation) = &self.journal_generation {
                super::journal::validate_generation(generation)?;
            }
            identifier(&self.view.0)?;
            self.reference.validate()?;
            return encode(self).map(|_| ());
        }
        match (self.version, self.journal_generation.as_deref()) {
            (VERSION, None) => {}
            (2, Some(generation)) if self.reference.namespace == ObservationNamespace::Acp => {
                super::journal::validate_generation(generation)?;
            }
            _ => return Err("unsupported or mismatched content binding generation".into()),
        }
        identifier(&self.view.0)?;
        self.reference.validate()?;
        encode(self).map(|_| ())
    }
}

impl ReadBinding {
    pub(crate) fn with_observation_cache(mut self, observed: bool) -> Result<Self, String> {
        self.observed_cache = observed;
        if observed {
            self.version = 3;
        }
        self.validate()?;
        Ok(self)
    }
}

fn identifier(value: &str) -> Result<(), String> {
    if value.is_empty() || value.len() > ID_BYTES {
        return Err("content identity exceeds its byte budget or is empty".into());
    }
    Ok(())
}
fn version(value: u8) -> Result<(), String> {
    if value != VERSION {
        return Err("unsupported content reference version".into());
    }
    Ok(())
}
fn encode(value: &impl Serialize) -> Result<String, String> {
    let encoded = serde_json::to_string(value).map_err(|e| e.to_string())?;
    if encoded.len() > METADATA_BYTES {
        return Err("content reference exceeds its metadata byte budget".into());
    }
    Ok(encoded)
}
fn decode<T: serde::de::DeserializeOwned>(encoded: &str) -> Result<T, String> {
    if encoded.len() > METADATA_BYTES {
        return Err("content reference exceeds its metadata byte budget".into());
    }
    serde_json::from_str(encoded).map_err(|e| format!("invalid content reference: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    fn note(projection: &super::super::BodyProjection) -> &serde_json::Value {
        let super::super::ProjectedBody::Note(note) = &projection.entries[0].1 else {
            panic!("expected a projected SDK note");
        };
        note
    }

    #[test]
    fn codex_diagnostics_preserve_public_text_and_refusals_remain_agent_content() {
        use super::super::ProjectedBody;
        use crate::adaptor::claude::DiagnosticSeverity::{Error, Warning};
        let reference = ContentReference {
            namespace: ObservationNamespace::Native,
            agent: "codex".into(),
            ..ContentReference::observed(&observed(9))
        };
        use serde_json::json;
        for (payload, severity, expected) in [
            (
                json!({"type":"task_complete","error":{"message":"provider limit","codex_error_info":{"sensitive":"never show"}}}),
                Error,
                "provider limit",
            ),
            (
                json!({"type":"turn_failed","error":"connection lost"}),
                Error,
                "connection lost",
            ),
            (
                json!({"type":"error","message":"try again","error":{"message":"duplicate"}}),
                Error,
                "try again",
            ),
            (
                json!({"type":"warning","message":"server restarting"}),
                Warning,
                "server restarting",
            ),
            (
                json!({"type":"turn_complete","error":{"message":"large-marker"}}),
                Error,
                "large-marker",
            ),
        ] {
            let input = json!({"type":"event_msg","payload":payload});
            let projected = reference.body_projection(&input.to_string()).unwrap();
            assert!(projected.complete);
            assert!(
                matches!(&projected.entries[..],[(0,ProjectedBody::Diagnostic{severity:level,text},true)] if *level==severity && text==expected)
            );
            let update = crate::replayed_update(
                crate::adaptor::codex::utterances_of(&input.to_string())
                    .pop()
                    .unwrap(),
            )
            .unwrap();
            let wire = serde_json::to_value(update).unwrap();
            assert_eq!(wire["sessionUpdate"], "agent_message_chunk");
            assert_eq!(wire["content"]["text"], expected);
        }
        for payload in [
            json!({"type":"task_complete","error":null}),
            json!({"type":"turn_complete","error":{"codex_error_info":"private"}}),
            json!({"type":"error","message":"   "}),
        ] {
            let projection = reference
                .body_projection(&json!({"type":"event_msg","payload":payload}).to_string())
                .unwrap();
            assert!(projection.entries.is_empty());
        }
        let refusal = json!({"type":"response_item","payload":{"type":"message","role":"assistant","content":[{"type":"refusal","refusal":"public assistant reply"}]}});
        let projected = reference.body_projection(&refusal.to_string()).unwrap();
        assert_eq!(
            note(&projected)["update"]["sessionUpdate"],
            "agent_message_chunk"
        );
        assert_eq!(
            note(&projected)["update"]["content"]["text"],
            "public assistant reply"
        );
        let context = json!({"type":"turn_context","payload":{"turn_id":"t","cwd":"/workspace","model":"m","sandbox_policy":{}}});
        assert!(
            reference
                .body_projection(&context.to_string())
                .unwrap()
                .complete
        );
        assert!(
            !reference
                .body_projection(r#"{"type":"turn_context","payload":{}}"#)
                .unwrap()
                .complete
        );
        let acp = ContentReference::observed(&observed(9));
        let notice = json!({"kind":"update","notification":{"sessionId":"s","update":{"sessionUpdate":"notice","severity":"warning","title":"transient"}}});
        let commands = json!({"kind":"update","notification":{"sessionId":"s","update":{
            "sessionUpdate":"available_commands_update","availableCommands":[]
        }}});
        let cursor = json!({"kind":"update","notification":{"sessionId":"s","update":{
            "sessionUpdate":"cursor_update","cursorId":"read:v1:opaque","anchor":null,"capabilities":{}
        }}});
        for control in [notice, commands, cursor.clone()] {
            let projected = acp.body_projection(&control.to_string()).unwrap();
            assert!(projected.complete && projected.entries.is_empty());
        }
        let mut malformed = cursor;
        malformed["notification"]["update"]["cursorId"] = json!("");
        assert!(
            !acp.body_projection(&malformed.to_string())
                .unwrap()
                .complete
        );
    }

    #[test]
    fn scaffold_projection_reuses_the_source_parser_without_promoting_system_facts() {
        let reference = ContentReference::observed(&observed(9));
        let prompt = r#"{"kind":"prompt","turn":"local","text":"marker","images":[],"files":[]}"#;
        let projected = reference.body_projection(prompt).unwrap();
        assert!(projected.complete);
        assert_eq!(projected.entries.len(), 1);
        assert_eq!(note(&projected)["update"]["content"]["text"], "marker");
        assert!(
            projected.entries[0].2,
            "the validated prompt starts a complete message"
        );
        let chunk = r#"{"kind":"update","notification":{"sessionId":"native","update":{"sessionUpdate":"agent_message_chunk","messageId":"same-message","content":{"type":"text","text":"marker"}}}}"#;
        let streamed = reference.body_projection(chunk).unwrap();
        assert!(streamed.complete);
        assert!(
            !streamed.entries[0].2,
            "an SDK chunk does not invent a complete message boundary"
        );
        assert_eq!(note(&streamed)["update"]["messageId"], "same-message");
        let echo = r#"{"kind":"update","turn":"local","notification":{"sessionId":"native","update":{"sessionUpdate":"user_message_chunk","content":{"type":"text","text":"marker"}}}}"#;
        let projected = reference.body_projection(echo).unwrap();
        assert!(projected.complete);
        assert!(projected.entries.is_empty());
        for source_only in [
            "{",
            r#"{"kind":"prompt_origin","turn":"local","token":"client","start":1,"end":2}"#,
            r#"{"kind":"gap","opening":"resume","incomplete_record":false,"interrupted_turn":null}"#,
        ] {
            let projected = reference.body_projection(source_only).unwrap();
            assert!(!projected.complete);
            assert!(projected.entries.is_empty());
        }
        assert!(
            reference
                .body_projection(&"x".repeat(64 * 1024 + 1))
                .is_err()
        );
        let native = ContentReference {
            namespace: ObservationNamespace::Native,
            agent: "claude".into(),
            ..reference
        };
        let scaffold = serde_json::to_string_pretty(
            &serde_json::json!({"type":"user","message":{"role":"user","content":"native marker"}}),
        )
        .unwrap();
        let projected = native.body_projection(&scaffold).unwrap();
        assert!(projected.complete);
        assert_eq!(
            note(&projected)["update"]["content"]["text"],
            "native marker"
        );
        assert!(
            projected.entries[0].2,
            "a native utterance remains a complete message"
        );
        assert!(!native.body_projection("{").unwrap().complete);
        assert!(!native.body_projection("{}").unwrap().complete);
        assert!(
            !native
                .body_projection(r#"{"type":"unknown"}"#)
                .unwrap()
                .complete
        );
    }
    #[test]
    fn codex_metadata_has_an_empty_complete_projection_without_masking_unknown_records() {
        let mut reference = ContentReference::observed(&observed(9));
        reference.namespace = ObservationNamespace::Native;
        reference.agent = "codex".into();
        for record in [
            serde_json::json!({"type":"session_meta","payload":{"id":"s","dynamic_tools":[]}}),
            serde_json::json!({"type":"compacted","payload":{"replacement_history":[]}}),
            serde_json::json!({"type":"response_item","payload":{"type":"reasoning","summary":[],"encrypted_content":"opaque"}}),
            serde_json::json!({"type":"event_msg","payload":{"type":"item_completed",
                "item":{"type":"CommandExecution","id":"call-1","aggregated_output":"tool output"}}}),
            serde_json::json!({"type":"event_msg","payload":{"type":"item_completed",
                "item":{"type":"McpToolCall","id":"call-2"}}}),
            serde_json::json!({"type":"event_msg","payload":{"type":"item_completed",
                "item":{"type":"FileChange","id":"call-3"}}}),
        ] {
            let result = reference.body_projection(&record.to_string()).unwrap();
            assert!(result.complete && result.entries.is_empty());
        }
        for record in [
            serde_json::json!({"type":"new_format","payload":{}}),
            serde_json::json!({"type":"session_meta","payload":{}}),
            serde_json::json!({"type":"compacted"}),
            serde_json::json!({"type":"event_msg","payload":{"type":"item_completed","item":{"type":"AgentMessage"}}}),
        ] {
            assert!(
                !reference
                    .body_projection(&record.to_string())
                    .unwrap()
                    .complete
            );
        }
    }
    #[test]
    fn codex_compaction_exposes_only_the_completed_item_in_record_order() {
        let mut reference = ContentReference::observed(&observed(9));
        reference.namespace = ObservationNamespace::Native;
        reference.agent = "codex".into();
        let item = serde_json::json!({"type":"event_msg","payload":{"type":"item_completed",
            "item":{"type":"ContextCompaction","id":"compact-7"}}});
        let state = serde_json::json!({"type":"compacted","payload":{
            "message":"private model context", "replacement_history":["private history"], "retained_context":"private"}});
        for records in [[&state, &item], [&item, &state]] {
            let updates: Vec<_> = records
                .into_iter()
                .flat_map(|record| {
                    reference
                        .body_projection(&record.to_string())
                        .unwrap()
                        .entries
                })
                .map(|(_, body, _)| match body {
                    super::super::ProjectedBody::Note(update) => update,
                    _ => panic!("expected a compaction update"),
                })
                .collect();
            assert_eq!(
                updates,
                [
                    serde_json::json!({"update":{"sessionUpdate":"compaction_update",
                "compactionId":"compact-7","status":"completed"}})
                ]
            );
        }
    }
    #[test]
    fn native_scaffold_facts_share_encoded_input_and_visible_tool_output_rules() {
        let mut reference = ContentReference::observed(&observed(9));
        reference.namespace = ObservationNamespace::Native;
        reference.agent = "codex".into();
        let arguments =
            serde_json::json!({"command":"echo visible","hidden":"not command text"}).to_string();
        let call = serde_json::json!({"type":"response_item","payload":{"type":"function_call","name":"Bash",
            "call_id":"exact","arguments":arguments,"input":{"command":"wrong fallback"}}});
        let projected = reference.body_projection(&call.to_string()).unwrap();
        assert!(
            matches!(&projected.transforms[..], [super::super::BodyTransform::JsonString { pointer, parsed: true }] if pointer == "/payload/arguments")
        );
        assert_eq!(
            note(&projected)["update"]["rawInput"]["command"],
            "echo visible"
        );
        let fallback = serde_json::json!({"type":"response_item","payload":{"type":"function_call","name":"Bash",
            "arguments":null,"input":"{\"command\":\"fallback\"}"}});
        assert!(
            matches!(&reference.body_projection(&fallback.to_string()).unwrap().transforms[..],
            [super::super::BodyTransform::JsonString { pointer, parsed: true }] if pointer == "/payload/input")
        );
        reference.agent = "claude".into();
        let output = format!(" \u{85}{} tail ", "中😀".repeat(4000));
        let block =
            serde_json::json!({"type":"tool_result","tool_use_id":"exact","content":output});
        let original =
            crate::replayed_update(crate::adaptor::claude::Utterance::ToolDone(block.clone()))
                .unwrap();
        let original = serde_json::to_value(original).unwrap();
        let shown = original["content"][0]["content"]["text"].as_str().unwrap();
        let record = serde_json::json!({"type":"user","message":{"content":[block]}});
        let projected = reference.body_projection(&record.to_string()).unwrap();
        let super::super::BodyTransform::ToolOutput {
            item,
            max_bytes,
            suffix,
        } = &projected.transforms[0]
        else {
            panic!("output policy missing")
        };
        assert_eq!(*item, 0);
        assert_eq!(*max_bytes, 16 * 1024);
        assert!(shown.ends_with(suffix));
        let head = shown.strip_suffix(suffix).unwrap();
        assert!(head.len() <= *max_bytes && head.len() + 7 > *max_bytes);
        assert!(head.starts_with("中😀"));
        assert_eq!(
            note(&projected)["update"]["content"][0]["content"]["text"],
            output
        );
    }

    fn observed(owner: u8) -> ObservationRef {
        ObservationRef {
            owner: DeviceId([owner; 32]),
            home: DeviceId([2; 32]),
            namespace: ObservationNamespace::Acp,
            agent: "any-registry-agent".into(),
            native_id: "opaque/observe/provider-id".into(),
            imported_at: khor_core::Millis(1),
            updated_at: None,
        }
    }
    #[test]
    fn metadata_owner_is_not_part_of_a_read_route_or_source_identity() {
        let view = SessionId("observe/view".into());
        let first = ContentLocator::observed(view.clone(), &observed(9)).unwrap();
        let second = ContentLocator::observed(view.clone(), &observed(7)).unwrap();
        assert_eq!(first, second);
        assert_eq!(first.home(), DeviceId([2; 32]));
        let encoded = first.encode().unwrap();
        assert_eq!(ContentLocator::decode(&encoded, &view).unwrap(), first);
        assert!(ContentLocator::decode(&encoded, &SessionId("different-view".into())).is_err());
        let binding = ReadBinding::new(view, first.reference().unwrap().clone()).unwrap();
        assert_eq!(binding.home(), DeviceId([2; 32]));
        assert_eq!(
            ReadBinding::decode(&binding.encode().unwrap(), binding.view()).unwrap(),
            binding
        );
    }
    #[test]
    fn source_hash_changes_for_each_identity_axis_and_stays_small_for_long_ids() {
        let mut reference = ContentReference::observed(&observed(9));
        reference.native_id = "n".repeat(4000);
        let binding = ReadBinding::new(SessionId("view".into()), reference.clone()).unwrap();
        assert!(binding.source_id().len() < 128);
        for next in [
            ContentReference {
                home: DeviceId([3; 32]),
                ..reference.clone()
            },
            ContentReference {
                agent: "another-agent".into(),
                ..reference.clone()
            },
            ContentReference {
                native_id: "other-id".into(),
                ..reference.clone()
            },
        ] {
            assert_ne!(
                ReadBinding::new(SessionId("view".into()), next)
                    .unwrap()
                    .source_id(),
                binding.source_id()
            );
        }
        let native = ContentReference {
            namespace: ObservationNamespace::Native,
            agent: "codex".into(),
            ..reference.clone()
        };
        let acp = ContentReference {
            namespace: ObservationNamespace::Acp,
            ..native.clone()
        };
        assert_ne!(
            ReadBinding::new(SessionId("view".into()), native)
                .unwrap()
                .source_id(),
            ReadBinding::new(SessionId("view".into()), acp)
                .unwrap()
                .source_id()
        );
        assert_ne!(
            ReadBinding::new(SessionId("other-view".into()), reference)
                .unwrap()
                .source_id(),
            binding.source_id()
        );
    }
    #[test]
    fn unsupported_or_oversized_references_are_rejected_without_guessing_a_provider() {
        let binding = ReadBinding::new(
            SessionId("view".into()),
            ContentReference::observed(&observed(9)),
        )
        .unwrap();
        let mut value: serde_json::Value =
            serde_json::from_str(&binding.encode().unwrap()).unwrap();
        value["version"] = 2.into();
        assert!(ReadBinding::decode(&value.to_string(), binding.view()).is_err());
        assert!(ReadBinding::decode(&"x".repeat(METADATA_BYTES + 1), binding.view()).is_err());
        let mut native = ContentReference::observed(&observed(9));
        native.namespace = ObservationNamespace::Native;
        assert!(native.validate().unwrap_err().contains("provider"));
    }

    #[test]
    fn journal_generation_is_an_exact_bounded_selector_not_a_native_identity_or_path() {
        let view = SessionId("view".into());
        let legacy =
            ReadBinding::new(view.clone(), ContentReference::observed(&observed(9))).unwrap();
        let encoded = legacy.encode().unwrap();
        assert!(!encoded.contains("journal_generation"));
        let selected = legacy
            .clone()
            .with_journal_generation(Some("0123456789abcdef0123456789abcdef"))
            .unwrap();
        assert_eq!(selected.reference(), legacy.reference());
        assert_ne!(selected.source_id(), legacy.source_id());
        assert!(selected.encode().unwrap().len() <= METADATA_BYTES);
        assert_eq!(
            ReadBinding::decode(&selected.encode().unwrap(), &view).unwrap(),
            selected
        );
        assert_eq!(ReadBinding::decode(&encoded, &view).unwrap(), legacy);
        for generation in [
            "",
            "../current",
            "0123456789ABCDEF0123456789ABCDEF",
            "0123456789abcdef0123456789abcdef/",
        ] {
            assert!(
                legacy
                    .clone()
                    .with_journal_generation(Some(generation))
                    .is_err()
            );
        }
        let mut value: serde_json::Value =
            serde_json::from_str(&selected.encode().unwrap()).unwrap();
        value["version"] = 1.into();
        assert!(ReadBinding::decode(&value.to_string(), &view).is_err());
        value["version"] = 2.into();
        value["reference"]["namespace"] = "native".into();
        value["reference"]["agent"] = "codex".into();
        assert!(ReadBinding::decode(&value.to_string(), &view).is_err());
    }

    #[test]
    fn metadata_budget_counts_the_serialized_form_not_only_raw_string_bytes() {
        let mut reference = ContentReference::observed(&observed(9));
        reference.agent = "\0".repeat(3000);
        reference.native_id = "\0".repeat(3000);
        assert!(
            ReadBinding::new(SessionId("view".into()), reference)
                .unwrap_err()
                .contains("metadata")
        );
    }

    #[test]
    fn canonical_content_opens_without_the_alias_record_or_metadata_owner() {
        use crate::session_content::{
            ContentEvent,
            journal::{Identity, Journal, Opening},
        };
        let tree = crate::testdir::TempTree::at("content-reference");
        std::fs::create_dir_all(tree.path()).unwrap();
        let observation = observed(9);
        let identity = Identity {
            home: observation.home,
            agent: observation.agent.clone(),
            native_id: observation.native_id.clone(),
        };
        let mut writer = Journal::open(&tree.path(), identity, Opening::New).unwrap();
        writer.commit_base().unwrap();
        writer
            .accept("turn", "canonical text", &[], &[], None)
            .unwrap();
        let reference = ContentReference::observed(&observation);
        let binding = ReadBinding::new(
            SessionId("observe/view-with-no-file".into()),
            reference.clone(),
        )
        .unwrap();
        assert!(!tree.path().join(".khor/observations").exists());
        let source = reference
            .resolve(&tree.path(), observation.home)
            .unwrap()
            .unwrap();
        let (mut file, parse) = source.open().unwrap();
        let prepared = crate::adaptor::transcript_page::prepare_read(
            &mut file,
            &binding.source_id(),
            None,
            false,
            &|| false,
        )
        .unwrap();
        let page = crate::adaptor::transcript_page::parse_prepared(
            prepared,
            &binding.source_id(),
            None,
            false,
            parse,
            &|| false,
        )
        .unwrap();
        assert!(page.events.iter().any(|event| matches!(
            &event.payload,
            ContentEvent::Update { update, .. } if update["update"]["content"]["text"] == "canonical text"
        )));
        assert!(reference.resolve(&tree.path(), DeviceId([1; 32])).is_err());
    }
}
