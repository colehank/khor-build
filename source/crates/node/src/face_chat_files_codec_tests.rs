use super::*;

#[test]
fn sync_and_async_streams_keep_the_entire_path_vector_beyond_the_old_control_frame() {
    let paths: Vec<String> = (0..8)
        .map(|index| format!("{index}/{}", "p".repeat(1024 * 1024)))
        .collect();
    let mut encoded = Vec::new();
    write(&paths, &mut encoded).unwrap();
    assert!(encoded.len() > crate::proto::MAX_FRAME);
    assert_eq!(read::<Vec<String>>(encoded.as_slice()).unwrap(), paths);
    let runtime = crate::face_reads::metadata_runtime_tests::runtime("chat-files-value-codec", 2);
    let received: Vec<String> = runtime.block_on(async {
        let (mut send, mut input) = tokio::io::duplex(CHUNK);
        let writing = tokio::spawn(async move {
            send.write_all(&encoded).await.unwrap();
        });
        let result = receive(&mut input, ()).await.unwrap();
        writing.await.unwrap();
        result
    });
    assert_eq!(received, paths);
}

#[test]
fn oversized_chunks_missing_terminators_and_trailing_values_are_never_complete_results() {
    let paths = vec!["one original path".to_owned()];
    let mut encoded = Vec::new();
    write(&paths, &mut encoded).unwrap();
    assert!(read::<Vec<String>>(&encoded[..encoded.len() - 4]).is_err());
    assert!(read::<Vec<String>>(((CHUNK + 1) as u32).to_be_bytes().as_slice()).is_err());
    let mut extra = Vec::new();
    {
        let mut framed = FramedWriter {
            output: &mut extra,
            current: Vec::with_capacity(CHUNK),
        };
        rmp_serde::encode::write_named(&mut framed, &paths).unwrap();
        rmp_serde::encode::write_named(&mut framed, &paths).unwrap();
        framed.finish().unwrap();
    }
    assert!(read::<Vec<String>>(extra.as_slice()).is_err());
    assert_eq!(read::<Vec<String>>(encoded.as_slice()).unwrap(), paths);
}
