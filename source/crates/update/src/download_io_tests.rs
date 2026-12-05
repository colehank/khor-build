use super::*;
use std::{
    io::Write,
    net::TcpListener,
    pin::Pin,
    sync::{
        Mutex,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    task::{Context, Poll},
    time::Instant,
};
use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};

struct OwnerGone(Arc<AtomicBool>);
impl Drop for OwnerGone {
    fn drop(&mut self) {
        self.0.store(true, Ordering::SeqCst);
    }
}
struct Control {
    hold_next: AtomicBool,
    started: mpsc::Sender<()>,
    release: Mutex<mpsc::Receiver<()>>,
    owner_gone: Arc<AtomicBool>,
}
#[derive(Clone)]
struct ControlledIo(Arc<Control>);
struct Release(Option<mpsc::Sender<()>>);
impl Drop for Release {
    fn drop(&mut self) {
        if let Some(send) = self.0.take() {
            let _ = send.send(());
        }
    }
}
impl ControlledIo {
    fn new() -> (Self, mpsc::Receiver<()>, Release) {
        let (started, wait) = mpsc::channel();
        let (send, release) = mpsc::channel();
        (
            Self(Arc::new(Control {
                hold_next: AtomicBool::new(false),
                started,
                release: Mutex::new(release),
                owner_gone: Arc::default(),
            })),
            wait,
            Release(Some(send)),
        )
    }
}
impl DownloadIo for ControlledIo {
    fn stage_owner(&self) -> Result<Option<Box<dyn std::any::Any + Send>>, String> {
        Ok(Some(Box::new(OwnerGone(self.0.owner_gone.clone()))))
    }
    fn run<T: Send + 'static>(
        &self,
        work: impl FnOnce() -> Result<T, String> + Send + 'static,
    ) -> Pin<Box<dyn std::future::Future<Output = Result<T, String>> + Send + 'static>> {
        let control = self.0.clone();
        Box::pin(async move {
            let hold = control.hold_next.swap(false, Ordering::SeqCst);
            tokio::task::spawn_blocking(move || {
                if hold {
                    control.started.send(()).unwrap();
                    control
                        .release
                        .lock()
                        .unwrap()
                        .recv_timeout(Duration::from_secs(5))
                        .unwrap();
                }
                work()
            })
            .await
            .map_err(|error| error.to_string())?
        })
    }
}
fn until(test: impl Fn() -> bool) {
    let by = Instant::now() + Duration::from_secs(5);
    while !test() {
        assert!(
            Instant::now() < by,
            "physical update cleanup did not finish"
        );
        std::thread::sleep(Duration::from_millis(5));
    }
}
fn active_stage(root: &Path) -> PathBuf {
    let stages: Vec<_> = std::fs::read_dir(root)
        .unwrap()
        .map(|v| v.unwrap().path())
        .collect();
    assert_eq!(stages.len(), 1);
    stages.into_iter().next().unwrap()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn cancelled_fetch_keeps_the_stage_and_owner_until_the_actual_body_write_returns() {
    let temp = tempfile::tempdir().unwrap();
    let bytes = include_bytes!("../tests/fixtures/asset.gz");
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/asset.gz", listener.local_addr().unwrap());
    let (continue_body, wait_body) = mpsc::channel();
    let server = std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(5)))
            .unwrap();
        stream
            .set_write_timeout(Some(Duration::from_secs(5)))
            .unwrap();
        let mut request = [0; 8192];
        stream.read(&mut request).unwrap();
        write!(
            stream,
            "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
            bytes.len()
        )
        .unwrap();
        stream.write_all(&bytes[..bytes.len() / 2]).unwrap();
        wait_body.recv_timeout(Duration::from_secs(5)).unwrap();
        stream.write_all(&bytes[bytes.len() / 2..]).unwrap();
    });
    let (trust, offer) = crate::trust::fixture_offer(url);
    let verification = trust.clone();
    let (io, started, release) = ControlledIo::new();
    let gone = io.0.owner_gone.clone();
    let observe = io.clone();
    let staging = temp.path().to_owned();
    let request = tokio::spawn(async move {
        let mut next = Some(continue_body);
        Download::fetch_with_io(
            offer,
            &trust,
            &staging,
            move |step| {
                if step.received < step.total {
                    if let Some(send) = next.take() {
                        observe.0.hold_next.store(true, Ordering::SeqCst);
                        send.send(()).unwrap();
                    }
                }
            },
            io,
        )
        .await
    });
    started.recv_timeout(Duration::from_secs(5)).unwrap();
    let stage = active_stage(temp.path());
    request.abort();
    assert!(matches!(request.await, Err(error) if error.is_cancelled()));
    assert!(stage.exists());
    assert!(!gone.load(Ordering::SeqCst));
    assert_eq!(
        crate::collect_downloads(temp.path(), &verification).unwrap(),
        0
    );
    drop(release);
    until(|| gone.load(Ordering::SeqCst) && !stage.exists());
    server.join().unwrap();
}

struct SplitInput {
    bytes: &'static [u8],
    offset: usize,
    io: ControlledIo,
}
impl AsyncRead for SplitInput {
    fn poll_read(
        mut self: Pin<&mut Self>,
        _: &mut Context<'_>,
        into: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        let half = self.bytes.len() / 2;
        if self.offset == half {
            self.io.0.hold_next.store(true, Ordering::SeqCst);
        }
        let end = if self.offset < half {
            half
        } else {
            self.bytes.len()
        };
        let end = end.min(self.offset + into.remaining());
        into.put_slice(&self.bytes[self.offset..end]);
        self.offset = end;
        Poll::Ready(Ok(()))
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn cancelled_peer_receive_keeps_the_stage_owner_through_the_started_write() {
    let temp = tempfile::tempdir().unwrap();
    let bytes = include_bytes!("../tests/fixtures/asset.gz");
    let (trust, offer) = crate::trust::fixture_offer("http://127.0.0.1/not-used".into());
    let verification = trust.clone();
    let (io, started, release) = ControlledIo::new();
    let gone = io.0.owner_gone.clone();
    let staging = temp.path().to_owned();
    let request = tokio::spawn(async move {
        let mut input = SplitInput {
            bytes,
            offset: 0,
            io: io.clone(),
        };
        Download::receive_with_io(offer, &trust, &mut input, &staging, io).await
    });
    started.recv_timeout(Duration::from_secs(5)).unwrap();
    let stage = active_stage(temp.path());
    request.abort();
    assert!(matches!(request.await, Err(error) if error.is_cancelled()));
    assert!(stage.exists());
    assert!(!gone.load(Ordering::SeqCst));
    assert_eq!(
        crate::collect_downloads(temp.path(), &verification).unwrap(),
        0
    );
    drop(release);
    until(|| gone.load(Ordering::SeqCst) && !stage.exists());
}

struct Output {
    bytes: Arc<Mutex<Vec<u8>>>,
    io: ControlledIo,
}
impl AsyncWrite for Output {
    fn poll_write(
        self: Pin<&mut Self>,
        _: &mut Context<'_>,
        bytes: &[u8],
    ) -> Poll<io::Result<usize>> {
        self.bytes.lock().unwrap().extend_from_slice(bytes);
        self.io.0.hold_next.store(true, Ordering::SeqCst);
        Poll::Ready(Ok(bytes.len()))
    }
    fn poll_flush(self: Pin<&mut Self>, _: &mut Context<'_>) -> Poll<io::Result<()>> {
        Poll::Ready(Ok(()))
    }
    fn poll_shutdown(self: Pin<&mut Self>, _: &mut Context<'_>) -> Poll<io::Result<()>> {
        Poll::Ready(Ok(()))
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn cancelled_archive_upload_keeps_the_verified_stage_until_the_physical_read_returns() {
    let temp = tempfile::tempdir().unwrap();
    let source = temp.path().join("source.gz");
    let staging = temp.path().join("staging");
    let bytes = include_bytes!("../tests/fixtures/asset.gz");
    std::fs::write(&source, bytes).unwrap();
    let (trust, offer) = crate::trust::fixture_offer("http://127.0.0.1/not-used".into());
    let download = Download::import(offer, &trust, &source, &staging).unwrap();
    let stage = download.directory.path().to_owned();
    let (io, started, release) = ControlledIo::new();
    let sent = Arc::new(Mutex::new(Vec::new()));
    let output = sent.clone();
    let request = tokio::spawn(async move {
        download
            .write_to_with_io(
                &mut Output {
                    bytes: output,
                    io: io.clone(),
                },
                io,
            )
            .await
    });
    started.recv_timeout(Duration::from_secs(5)).unwrap();
    request.abort();
    assert!(matches!(request.await, Err(error) if error.is_cancelled()));
    assert!(stage.exists());
    assert_eq!(crate::collect_downloads(&staging, &trust).unwrap(), 0);
    assert_eq!(sent.lock().unwrap().as_slice(), bytes);
    drop(release);
    until(|| !stage.exists());
}
