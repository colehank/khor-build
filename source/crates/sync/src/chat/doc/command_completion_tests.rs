use super::*;
use crate::testutil::me;

fn record(from: &Sender) -> CommandRecord {
    CommandRecord {
        id: "command-local-completion".into(),
        line: "/id --reset machine".into(),
        owner: from.id.clone(),
        owner_name: from.name.clone(),
        status: "running".into(),
        started_at_ms: 100,
        ..Default::default()
    }
}

#[test]
fn a_completion_cannot_create_a_missing_claim_or_change_its_executor() {
    let doc = ChatDoc::new(701).unwrap();
    let owner = me("original-executor");
    let mut final_record = record(&owner);
    final_record.status = "done".into();
    final_record.ended_at_ms = Some(200);
    assert_eq!(
        doc.complete_command(&owner, &final_record).unwrap_err(),
        "command receipt was not claimed"
    );
    assert!(doc.messages().is_empty());
    let running = record(&owner);
    doc.command(&owner, &running).unwrap();
    assert_eq!(
        doc.complete_command(&me("another-executor"), &final_record)
            .unwrap_err(),
        "command receipt belongs to another executor"
    );
    assert_eq!(doc.messages()[0].command.as_ref(), Some(&running));
}

#[test]
fn a_completion_keeps_the_original_final_answer_and_replication_without_an_extra_message() {
    let doc = ChatDoc::new(702).unwrap();
    let peer = ChatDoc::new(703).unwrap();
    let owner = me("original-executor");
    let mut completed = record(&owner);
    doc.command(&owner, &completed).unwrap();
    completed.status = "done".into();
    completed.ended_at_ms = Some(200);
    completed.stdout = "first durable answer".into();
    doc.complete_command(&owner, &completed).unwrap();
    let mut changed = completed.clone();
    changed.stdout = "must not replace the final answer".into();
    changed.ended_at_ms = Some(300);
    doc.complete_command(&owner, &changed).unwrap();
    doc.command(&owner, &changed).unwrap();
    assert_eq!(doc.messages().len(), 1);
    assert_eq!(doc.messages()[0].command.as_ref(), Some(&completed));
    peer.merge(&doc.changes_since(&peer.version()).unwrap())
        .unwrap();
    assert_eq!(peer.messages().len(), 1);
    assert_eq!(peer.messages()[0].command.as_ref(), Some(&completed));
}

#[test]
fn a_completion_cannot_replace_a_claim_with_another_running_value() {
    let doc = ChatDoc::new(704).unwrap();
    let owner = me("original-executor");
    let running = record(&owner);
    doc.command(&owner, &running).unwrap();
    let mut changed = running.clone();
    changed.stdout = "unfinished".into();
    assert_eq!(
        doc.complete_command(&owner, &changed).unwrap_err(),
        "command receipt is not complete"
    );
    assert_eq!(doc.messages()[0].command.as_ref(), Some(&running));
}
