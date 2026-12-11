use super::*;
use std::net::Shutdown;
use std::sync::Weak;

fn shared() -> Arc<Shared> {
    Arc::new(Shared {
        ring: Mutex::new(Ring::default()),
        clients: Mutex::new(Vec::new()),
        model: Mutex::new(None),
        changes: AtomicU64::new(0),
    })
}

fn attach(
    shared: &Arc<Shared>,
) -> (
    TcpStream,
    std::thread::JoinHandle<()>,
    Weak<std::sync::atomic::AtomicUsize>,
) {
    let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let viewer = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
    viewer
        .set_read_timeout(Some(Duration::from_secs(2)))
        .unwrap();
    let (socket, _) = listener.accept().unwrap();
    let mut readable = socket.try_clone().unwrap();
    let client = Client::new(socket).unwrap();
    let writer_alive = Arc::downgrade(&client.queued);
    let input = ClientInput {
        shared: shared.clone(),
        identity: client.identity.clone(),
    };
    shared.clients.lock().unwrap().push(client);
    let reader = std::thread::spawn(move || {
        let _input = input;
        // The actual input decoder sees EOF, with no PTY output to make
        // the broadcast loop discover that this attachment has gone.
        assert!(read_client_frame::<ClientOp>(&mut readable).is_err());
    });
    (viewer, reader, writer_alive)
}

#[test]
fn quiet_input_eof_closes_the_socket_and_releases_its_waiting_writer() {
    let shared = shared();
    let (mut viewer, reader, writer_alive) = attach(&shared);
    assert_eq!(shared.clients.lock().unwrap().len(), 1);
    viewer.shutdown(Shutdown::Write).unwrap();
    reader.join().unwrap();
    assert!(shared.clients.lock().unwrap().is_empty());
    assert_eq!(viewer.read(&mut [0]).unwrap(), 0);
    let end = Instant::now() + Duration::from_secs(2);
    while writer_alive.strong_count() != 0 {
        assert!(Instant::now() < end, "the idle writer still owns its queue");
        std::thread::sleep(Duration::from_millis(1));
    }
}

#[test]
fn input_eof_removes_only_its_attachment_and_other_output_keeps_flowing() {
    let shared = shared();
    let (first, first_reader, _) = attach(&shared);
    let (mut second, second_reader, _) = attach(&shared);
    first.shutdown(Shutdown::Write).unwrap();
    first_reader.join().unwrap();
    let remaining = shared.clients.lock().unwrap();
    assert_eq!(remaining.len(), 1);
    assert!(remaining[0].feed(&Arc::from(&b"still attached"[..])));
    drop(remaining);
    let mut output = [0; 14];
    second.read_exact(&mut output).unwrap();
    assert_eq!(&output, b"still attached");
    second.shutdown(Shutdown::Write).unwrap();
    second_reader.join().unwrap();
    assert!(shared.clients.lock().unwrap().is_empty());
}
