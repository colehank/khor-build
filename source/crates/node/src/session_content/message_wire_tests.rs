//! Actual MessagePack shapes exchanged with a pre-index owner/client.
use crate::{
    adaptor::transcript_page::{self, PreparedRead},
    proto::{decode, encode},
    session_content::{
        ContentReference, ReadBinding,
        remote::{Action, Reply},
    },
};
use khor_core::{DeviceId, ObservationNamespace, SessionId};
use serde::{Deserialize, Serialize};
use std::{fs::File, io::Write};

// These are the Window variants from the unextended protocol. Serde's
// MessagePack representation uses the variant name and positional fields.
#[derive(Serialize, Deserialize)]
enum LegacyAction {
    Window {
        binding: ReadBinding,
        request: String,
        cursor: Option<LegacyCursor>,
        newer: bool,
    },
}
// Keep the pre-index cursor schema independent from the current Cursor. An
// unknown trailing field in a positional MessagePack struct is not equivalent
// to an unknown key in a struct encoded as a map.
#[derive(Serialize, Deserialize)]
struct LegacyCursor {
    source: String,
    file: String,
    len: u64,
    modified: (u64, u32),
    position: LegacyPosition,
    pending: Option<LegacyPending>,
    waiting_for_append: bool,
}
#[derive(Serialize, Deserialize)]
struct LegacyPosition {
    start: u64,
    end: u64,
    item: usize,
}
#[derive(Serialize, Deserialize)]
struct LegacyPending {
    start: u64,
    missing_start: bool,
}
#[derive(Serialize, Deserialize)]
enum LegacyReply {
    Window { source: String, read: PreparedRead },
}

fn binding(namespace: ObservationNamespace) -> ReadBinding {
    ReadBinding::new(
        SessionId("tui/session".into()),
        ContentReference {
            home: DeviceId([3; 32]),
            namespace,
            agent: "codex".into(),
            native_id: "session".into(),
        },
    )
    .unwrap()
}
fn request(binding: &ReadBinding, messages: bool) -> Action {
    Action::Window {
        binding: binding.clone(),
        request: "a".repeat(32),
        cursor: None,
        newer: false,
        messages,
        directory: false,
        activity: None,
    }
}

#[test]
fn observation_bindings_keep_the_cache_flag_in_its_own_wire_slot() {
    let base = binding(ObservationNamespace::Acp);
    for generation in [None, Some("0123456789abcdef0123456789abcdef")] {
        let journal = base.clone().with_journal_generation(generation).unwrap();
        let cache = journal.clone().with_observation_cache(true).unwrap();
        for original in [journal, cache] {
            let action = Action::Begin {
                binding: original.clone(),
                request: "a".repeat(32),
            };
            let decoded: Action = decode(&encode(&action).unwrap()).unwrap();
            decoded.validate().unwrap();
            let Action::Begin { binding, .. } = decoded else {
                panic!("expected begin");
            };
            assert_eq!(binding, original);
            let json = original.encode().unwrap();
            assert_eq!(json.contains("journal_generation"), generation.is_some());
            assert_eq!(
                ReadBinding::decode(&json, original.view()).unwrap(),
                original
            );
        }
    }
}

#[test]
fn legacy_window_requests_and_replies_round_trip_with_raw_and_message_clients() {
    let binding = binding(ObservationNamespace::Acp);
    let source = binding.source_id();
    let mut file = tempfile::tempfile().unwrap();
    writeln!(
        file,
        "{}",
        serde_json::json!({"kind":"prompt","turn":"one","text":"hello","files":[],"images":[]})
    )
    .unwrap();
    let read = transcript_page::prepare_read(&mut file, &source, None, false, &|| false).unwrap();
    let old = LegacyAction::Window {
        binding: binding.clone(),
        request: "a".repeat(32),
        cursor: None,
        newer: false,
    };
    let action: Action = decode(&encode(&old).unwrap()).unwrap();
    assert!(matches!(
        &action,
        Action::Window {
            messages: false,
            directory: false,
            activity: None,
            newer: false,
            cursor: None,
            ..
        }
    ));
    action.validate().unwrap();
    let current_reply = Reply::Window {
        source: source.clone(),
        read: read.clone(),
    };
    current_reply.validate_for(&action).unwrap();
    let LegacyReply::Window {
        source: decoded,
        read: legacy_read,
    } = decode(&encode(&current_reply).unwrap()).unwrap();
    assert_eq!(decoded, source);
    legacy_read.validate_request(None, false).unwrap();

    for messages in [true, false] {
        let requested = request(&binding, messages);
        let bytes = encode(&requested).unwrap();
        let upgraded: Action = decode(&bytes).unwrap();
        assert!(matches!(upgraded, Action::Window {messages: enabled, ..} if enabled == messages));
        let old_action: LegacyAction = decode(&bytes).unwrap();
        let LegacyAction::Window {
            binding: old_binding,
            request: token,
            cursor,
            newer,
        } = old_action;
        assert_eq!(old_binding.source_id(), source);
        assert_eq!(token, "a".repeat(32));
        assert!(cursor.is_none() && !newer);
        let old_reply = LegacyReply::Window {
            source: source.clone(),
            read: read.clone(),
        };
        let reply: Reply = decode(&encode(&old_reply).unwrap()).unwrap();
        reply.validate_for(&requested).unwrap();
    }
}

#[test]
fn indexed_replies_require_an_opted_in_acp_request_for_the_same_source() {
    let acp = binding(ObservationNamespace::Acp);
    let native = binding(ObservationNamespace::Native);
    let root = tempfile::tempdir().unwrap();
    let mut file = File::create_new(root.path().join("journal")).unwrap();
    writeln!(
        file,
        "{}",
        serde_json::json!({"kind":"prompt","turn":"one","text":"hello","files":[],"images":[]})
    )
    .unwrap();
    let read = transcript_page::messages::prepare(
        root.path(),
        &mut File::open(root.path().join("journal")).unwrap(),
        &acp.source_id(),
        None,
        false,
        &|| File::open(root.path().join("journal")),
        &|| false,
    )
    .unwrap()
    .unwrap();
    let reply = Reply::Messages {
        source: acp.source_id(),
        read: read.clone(),
    };
    let bytes = encode(&reply).unwrap();
    let reply: Reply = decode(&bytes).unwrap();
    reply.validate_for(&request(&acp, true)).unwrap();
    assert!(reply.validate_for(&request(&acp, false)).is_err());
    assert!(reply.validate_for(&request(&native, true)).is_err());
    let wrong_namespace = Reply::Messages {
        source: native.source_id(),
        read,
    };
    assert!(
        wrong_namespace
            .validate_for(&request(&native, true))
            .is_err()
    );
}

#[test]
fn a_nonempty_indexed_tail_cursor_survives_new_and_old_window_codecs() {
    let acp = binding(ObservationNamespace::Acp);
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("journal");
    let mut writer = File::create(&path).unwrap();
    for text in ["A", "B"] {
        writeln!(
            writer,
            "{}",
            serde_json::json!({
                "kind":"update","turn":"t","notification":{"sessionId":"s","update":{
                    "sessionUpdate":"agent_message_chunk","content":{"type":"text","text":text}
                }}
            })
        )
        .unwrap();
    }
    let source = acp.source_id();
    let cursor = transcript_page::messages::prepare(
        root.path(),
        &mut File::open(&path).unwrap(),
        &source,
        None,
        false,
        &|| File::open(&path),
        &|| false,
    )
    .unwrap()
    .unwrap()
    .into_page(&source, None, false, &|| false)
    .unwrap()
    .newer;
    let expected = serde_json::to_value(&cursor).unwrap();
    assert_eq!(expected["logical_tail_start"].as_u64(), Some(0));

    let request = Action::Window {
        binding: acp,
        request: "a".repeat(32),
        cursor: Some(cursor),
        newer: true,
        messages: true,
        directory: false,
        activity: None,
    };
    let bytes = encode(&request).unwrap();
    let upgraded: Action = decode(&bytes).unwrap();
    let Action::Window {
        cursor: Some(retained),
        messages: true,
        directory: false,
        activity: None,
        newer: true,
        ..
    } = upgraded
    else {
        panic!("indexed client lost its tail cursor");
    };
    assert_eq!(serde_json::to_value(&retained).unwrap(), expected);

    let legacy: LegacyAction = decode(&bytes).unwrap();
    let LegacyAction::Window {
        cursor: Some(old),
        newer: true,
        ..
    } = &legacy
    else {
        panic!("legacy owner lost its raw continuation");
    };
    let mut raw = expected;
    raw.as_object_mut().unwrap().remove("logical_tail_start");
    assert_eq!(serde_json::to_value(old).unwrap(), raw);
    let upgraded: Action = decode(&encode(&legacy).unwrap()).unwrap();
    let Action::Window {
        cursor: Some(unmarked),
        messages: false,
        directory: false,
        activity: None,
        newer: true,
        ..
    } = upgraded
    else {
        panic!("upgraded owner rejected the legacy positional cursor");
    };
    let unmarked = serde_json::to_value(unmarked).unwrap();
    assert!(unmarked["logical_tail_start"].is_null());
    for (field, value) in raw.as_object().unwrap() {
        assert_eq!(&unmarked[field], value);
    }
}

#[test]
fn turn_directory_option_is_an_ordinary_bounded_window_to_a_legacy_owner() {
    let binding = binding(ObservationNamespace::Native);
    let mut action = request(&binding, false);
    let Action::Window { directory, .. } = &mut action else {
        unreachable!()
    };
    *directory = true;
    let legacy: LegacyAction = decode(&encode(&action).unwrap()).unwrap();
    assert!(matches!(
        legacy,
        LegacyAction::Window {
            newer: false,
            cursor: None,
            ..
        }
    ));
    let source = binding.source_id();
    let mut file = tempfile::tempfile().unwrap();
    let legacy_reply = LegacyReply::Window {
        source: source.clone(),
        read: transcript_page::prepare_read(&mut file, &source, None, false, &|| false).unwrap(),
    };
    let received: Reply = decode(&encode(&legacy_reply).unwrap()).unwrap();
    received.validate_for(&action).unwrap(); // the caller maps this known legacy reply to Unsupported
}

#[test]
fn activity_lookup_is_an_additive_named_window_option_with_legacy_fallback() {
    use crate::session_content::turn_directory::activity::ActivityQuery;
    let binding = binding(ObservationNamespace::Acp);
    let source = binding.source_id();
    let mut file = tempfile::tempfile().unwrap();
    writeln!(file, "{{}}").unwrap();
    let read = transcript_page::prepare_read(&mut file, &source, None, false, &|| false).unwrap();
    let cursor = transcript_page::FileVersion::of(&file)
        .unwrap()
        .end_cursor(&source);
    let action = Action::Window {
        binding: binding.clone(),
        request: "a".repeat(32),
        cursor: Some(cursor),
        newer: false,
        messages: false,
        directory: false,
        activity: Some(ActivityQuery::Locate { positions: vec![] }),
    };
    action.validate().unwrap();
    let bytes = encode(&action).unwrap();
    let legacy: LegacyAction = decode(&bytes).unwrap();
    assert!(matches!(legacy, LegacyAction::Window { newer: false, .. }));
    let reply = Reply::Window { source, read };
    reply.validate_for(&action).unwrap();
}

#[test]
fn activity_summaries_preserve_optional_fields_across_peer_and_resident_frames() {
    use crate::{
        ipc, proto,
        session_content::turn_directory::activity::{
            ActivityQuery, ActivityRead, ActivityState, ToolGroup, ToolPosition, ToolPresentation,
            ToolPreview, ToolSummary,
        },
    };
    let binding = binding(ObservationNamespace::Acp);
    let source = binding.source_id();
    let mut file = tempfile::tempfile().unwrap();
    writeln!(file, "{}", "x".repeat(128)).unwrap();
    let snapshot = transcript_page::FileVersion::of(&file)
        .unwrap()
        .end_cursor(&source);
    let mut read = ActivityRead::state(ActivityState::Ready);
    // Every combination of missing fields before a required field. Include
    // distinct call and preview labels so shifting a slot cannot pass unnoticed.
    for mask in 0..128_u64 {
        let position = ToolPosition {
            start: mask,
            end: mask + 1,
            item: 0,
        };
        let flag = |bit: u64| mask & bit != 0;
        let presentation = ToolPresentation {
            name: flag(1).then(|| "read_file".into()),
            locations: flag(2).then(|| vec!["src/main.rs".into()]),
            location_lines: flag(4).then(|| [("src/main.rs".into(), 17)].into()),
            action: "read".into(),
            subject: Some("source".into()),
        };
        let group = ToolGroup {
            media_count: usize::from(flag(8)),
            media_revision: flag(8).then(|| position.clone()),
            latest: Some(ToolPreview {
                presentation: flag(16).then(|| presentation.clone()),
                id: format!("latest-{mask}"),
                title: "Read source".into(),
                kind: "read".into(),
                status: "completed".into(),
            }),
            position: position.clone(),
            count: 128,
            closed: true,
        };
        read.calls.push(ToolSummary {
            media_count: usize::from(flag(32)),
            media_revision: flag(32).then(|| position.clone()),
            presentation: flag(64).then_some(presentation),
            position: position.clone(),
            id: format!("call-{mask}"),
            title: "Inspect".into(),
            kind: "read".into(),
            status: "completed".into(),
            detail: true,
            group: group.clone(),
            span: group,
            selected: position,
        });
    }
    let action = Action::Window {
        binding,
        request: "a".repeat(32),
        cursor: Some(snapshot.clone()),
        newer: false,
        messages: false,
        directory: false,
        activity: Some(ActivityQuery::Locate {
            positions: read.calls.iter().map(|c| c.selected.clone()).collect(),
        }),
    };
    action.validate().unwrap();
    let reply = Reply::Activities {
        source,
        snapshot,
        read,
    };
    let expected = serde_json::to_value(&reply).unwrap();
    let frame = proto::encode_response(&proto::Response::ContentRead { reply }).unwrap();
    let proto::Response::ContentRead { reply } = proto::answer(&frame).unwrap() else {
        panic!()
    };
    reply.validate_for(&action).unwrap();
    assert_eq!(serde_json::to_value(&reply).unwrap(), expected);
    let local = ipc::Reply::ContentRead { reply };
    let frame = encode(&local).unwrap();
    ipc::validate_reply(&local, frame.len()).unwrap();
    let ipc::Reply::ContentRead { reply } = decode(&frame).unwrap() else {
        panic!()
    };
    reply.validate_for(&action).unwrap();
    assert_eq!(serde_json::to_value(reply).unwrap(), expected);
}
