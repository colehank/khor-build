use super::*;
use crate::face_reads::metadata_runtime_tests::until;
use std::{
    process::{Child, Command},
    sync::mpsc,
    time::Duration,
};

fn source() -> (tempfile::TempDir, PathBuf, Source) {
    let root = tempfile::tempdir().unwrap();
    let directory = root.path().join(".khor/uploads/chat/private-stage");
    fs::create_dir_all(&directory).unwrap();
    let path = directory.join("body.txt");
    fs::write(&path, b"original staging bytes").unwrap();
    let source = Source::new(root.path(), &path).unwrap();
    (root, path, source)
}

struct ChildGuard(Option<Child>);
impl Drop for ChildGuard {
    fn drop(&mut self) {
        if let Some(mut child) = self.0.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

#[test]
fn cleanup_waits_for_a_real_other_process_read_lease_before_deleting_the_source() {
    let (root, path, source) = source();
    let directory = path.parent().unwrap().to_owned();
    let (_, lease) = source.token().paths(root.path()).unwrap();
    let ready = root.path().join("child.ready");
    let release = root.path().join("child.release");
    let mut child = ChildGuard(Some(
        Command::new("python3")
            .args([
                "-B",
                "-S",
                "-c",
                r#"
import fcntl,pathlib,sys,time
with open(sys.argv[1], 'r+b', buffering=0) as source:
 fcntl.flock(source.fileno(), fcntl.LOCK_SH)
 assert source.read(7) == b'active\n'
 pathlib.Path(sys.argv[2]).write_text('locked')
 end=time.monotonic()+15
 while not pathlib.Path(sys.argv[3]).exists():
  assert time.monotonic()<end
  time.sleep(.01)
"#,
            ])
            .arg(lease)
            .arg(&ready)
            .arg(&release)
            .spawn()
            .unwrap(),
    ));
    until(|| ready.exists());
    let (done, finished) = mpsc::channel();
    let cleanup = std::thread::spawn(move || {
        drop(source);
        done.send(()).unwrap();
    });
    assert!(finished.recv_timeout(Duration::from_millis(100)).is_err());
    assert_eq!(fs::read(&path).unwrap(), b"original staging bytes");
    fs::write(release, b"finish").unwrap();
    let status = child.0.as_mut().unwrap().wait().unwrap();
    child.0.take();
    assert!(status.success());
    finished.recv_timeout(Duration::from_secs(5)).unwrap();
    cleanup.join().unwrap();
    assert!(!directory.exists());
}

#[test]
fn all_actual_readers_keep_the_stage_and_the_last_one_can_clean_an_exited_gui() {
    let (root, path, mut source) = source();
    let token = source.token();
    let paths = vec![path.display().to_string()];
    let first = pin(root.path(), &token, &paths).unwrap();
    let last = pin(root.path(), &token, &paths).unwrap();
    // Closing the GUI descriptor without its cleanup models process exit.
    drop(source.file.take());
    drop(source);
    drop(first);
    assert_eq!(fs::read(&path).unwrap(), b"original staging bytes");
    drop(last);
    assert!(!path.parent().unwrap().exists());
    assert!(pin(root.path(), &token, &paths).is_err());
}

#[test]
fn a_late_descriptor_observes_the_closed_marker_and_cannot_reopen_a_cleaned_stage() {
    let (root, path, source) = source();
    let token = source.token();
    let (_, lease) = token.paths(root.path()).unwrap();
    let mut late = File::open(lease).unwrap();
    drop(source);
    late.lock_shared().unwrap();
    let mut marker = [0; 7];
    late.read_exact(&mut marker).unwrap();
    assert_eq!(&marker, CLOSED);
    assert!(pin(root.path(), &token, &[path.display().to_string()]).is_err());
}

#[test]
fn a_batch_marker_waits_for_its_actual_reader_and_never_deletes_the_picked_source() {
    let root = tempfile::tempdir().unwrap();
    let picked = root.path().join("picked.txt");
    fs::write(&picked, b"the picked source stays").unwrap();
    let source = Source::batch(root.path()).unwrap();
    let token = source.token();
    let (_, path) = token.paths(root.path()).unwrap();
    let directory = path.parent().unwrap().to_owned();
    let physical = pin(root.path(), &token, &[picked.display().to_string()]).unwrap();
    let (done, finished) = mpsc::channel();
    let cleanup = std::thread::spawn(move || {
        drop(source);
        done.send(()).unwrap();
    });
    assert!(finished.recv_timeout(Duration::from_millis(100)).is_err());
    assert!(directory.exists());
    drop(physical);
    finished.recv_timeout(Duration::from_secs(5)).unwrap();
    cleanup.join().unwrap();
    assert!(!directory.exists());
    assert_eq!(fs::read(picked).unwrap(), b"the picked source stays");
}

#[test]
fn traversal_a_wrong_source_or_a_payload_disguised_as_a_lease_cannot_be_pinned() {
    let (root, path, source) = source();
    let paths = vec![path.display().to_string()];
    for token in [
        Token {
            directory: "../outside".into(),
            ..source.token()
        },
        Token {
            source: Some("../body.txt".into()),
            ..source.token()
        },
        Token {
            lease: "body.txt".into(),
            ..source.token()
        },
    ] {
        assert!(pin(root.path(), &token, &paths).is_err());
    }
    assert!(pin(root.path(), &source.token(), &[]).is_err());
    assert!(
        pin(
            root.path(),
            &source.token(),
            &[root.path().join("other").display().to_string()]
        )
        .is_err()
    );
    assert_eq!(fs::read(&path).unwrap(), b"original staging bytes");
}
