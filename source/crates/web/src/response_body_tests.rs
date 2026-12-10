use super::*;
use std::task::Waker;

fn data(body: &mut ResponseBody) -> Bytes {
    match Pin::new(body).poll_frame(&mut Context::from_waker(Waker::noop())) {
        Poll::Ready(Some(Ok(frame))) => frame.into_data().unwrap(),
        _ => panic!("a captured reply has its next data frame ready"),
    }
}

#[test]
fn captured_file_chunks_preserve_legacy_bytes_length_and_escaping() {
    for text in [
        String::new(),
        "quote \" slash \\ newline\n tab\t 雪 🌱\u{2028}".repeat(JSON_CHUNK / 20),
        "\u{1}".repeat(JSON_CHUNK + 1),
        "s".repeat(12 * 1024 * 1024),
    ] {
        let file = khor_gui_core::files::FileText {
            total: u64::MAX,
            at_ms: u64::MAX,
            text,
            cut: true,
            binary: false,
            digest: "abcdef0123456789".repeat(4),
        };
        let original = serde_json::to_vec(&file).unwrap();
        let captured = ReplyBody::json(&file).unwrap();
        assert!(captured.chunks.iter().all(|bytes| {
            !bytes.is_empty() && bytes.len() <= JSON_CHUNK && bytes.capacity() <= JSON_CHUNK
        }));
        let mut body = captured.into_http(None);
        let mut actual = Vec::new();
        while !body.is_end_stream() {
            assert_eq!(
                body.size_hint().exact(),
                Some((original.len() - actual.len()) as u64)
            );
            actual.extend_from_slice(&data(&mut body));
        }
        assert_eq!(actual, original);
        assert_eq!(body.size_hint().exact(), Some(0));
    }
}

#[test]
fn cancelled_body_keeps_its_seat_in_an_outstanding_frame_and_its_clone() {
    let seats = Arc::new(tokio::sync::Semaphore::new(1));
    let permit = seats.clone().try_acquire_owned().unwrap();
    let reply = ReplyBody::json(&"s".repeat(2 * JSON_CHUNK)).unwrap();
    let mut body = reply.into_http(Some(permit));
    let first = data(&mut body);
    let buffered = first.clone();
    assert!(!body.is_end_stream());
    drop(body);
    assert_eq!(seats.available_permits(), 0);
    drop(first);
    assert_eq!(seats.available_permits(), 0);
    drop(buffered);
    assert_eq!(seats.available_permits(), 1);
}

#[test]
fn last_frame_holds_the_seat_after_the_body_reports_eof() {
    let seats = Arc::new(tokio::sync::Semaphore::new(1));
    let permit = seats.clone().try_acquire_owned().unwrap();
    let mut body = ReplyBody::from(b"reply".to_vec()).into_http(Some(permit));
    let buffered = data(&mut body);
    assert!(body.is_end_stream());
    assert_eq!(body.size_hint().exact(), Some(0));
    assert_eq!(seats.available_permits(), 0);
    drop(body);
    assert_eq!(seats.available_permits(), 0);
    assert_eq!(buffered.as_ref(), b"reply");
    drop(buffered);
    assert_eq!(seats.available_permits(), 1);
}

#[test]
fn cancelling_before_the_first_frame_returns_the_seat() {
    let seats = Arc::new(tokio::sync::Semaphore::new(1));
    let permit = seats.clone().try_acquire_owned().unwrap();
    let body = ReplyBody::json(&"s".repeat(2 * JSON_CHUNK))
        .unwrap()
        .into_http(Some(permit));
    assert_eq!(seats.available_permits(), 0);
    drop(body);
    assert_eq!(seats.available_permits(), 1);
}

#[test]
fn serialization_failure_cannot_return_a_partial_http_reply() {
    struct Failed;
    impl serde::Serialize for Failed {
        fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
            use serde::ser::SerializeSeq;
            let mut output = serializer.serialize_seq(Some(2))?;
            output.serialize_element(&"s".repeat(2 * JSON_CHUNK))?;
            Err(serde::ser::Error::custom("capture failed before headers"))
        }
    }
    assert_eq!(
        ReplyBody::json(&Failed).err().as_deref(),
        Some("capture failed before headers")
    );
}
