use crate::{Offer, PackageStage, TrustRoot};
use sha2::{Digest, Sha256};
use std::{
    io::{self, Read},
    path::{Path, PathBuf},
    sync::Arc,
    time::Duration,
};

/// The caller supplies the execution and lifetime of physical update work.
/// A job owns every file and staging lease that it can still touch.
pub trait DownloadIo: Clone + Send + Sync + 'static {
    /// The owner must outlive the staging lease and its physical cleanup.
    fn stage_owner(&self) -> Result<Option<Box<dyn std::any::Any + Send>>, String> {
        Ok(None)
    }

    fn run<T: Send + 'static>(
        &self,
        work: impl FnOnce() -> Result<T, String> + Send + 'static,
    ) -> std::pin::Pin<Box<dyn std::future::Future<Output = Result<T, String>> + Send + 'static>>;
}

#[derive(Clone, Copy)]
struct TokioIo;
impl DownloadIo for TokioIo {
    fn run<T: Send + 'static>(
        &self,
        work: impl FnOnce() -> Result<T, String> + Send + 'static,
    ) -> std::pin::Pin<Box<dyn std::future::Future<Output = Result<T, String>> + Send + 'static>>
    {
        Box::pin(async move {
            tokio::task::spawn_blocking(work)
                .await
                .map_err(|error| error.to_string())?
        })
    }
}

struct Stage {
    package: PackageStage,
    // Stage is shared by blocking jobs. Close/remove the package before
    // releasing its caller's lifetime; the mutex only makes that guard Sync.
    _owner: Option<std::sync::Mutex<Box<dyn std::any::Any + Send>>>,
}
impl Stage {
    fn path(&self) -> &Path {
        self.package.path()
    }
}

struct ArchiveFile {
    // Close the file before releasing the last staging lease, also on Windows.
    file: std::fs::File,
    _stage: Arc<Stage>,
}

#[derive(Clone, Copy, Debug)]
pub struct DownloadProgress {
    pub received: u64,
    pub total: u64,
}

pub struct Download {
    directory: Arc<Stage>,
    archive: PathBuf,
    offer: Offer,
}

#[cfg(test)]
#[path = "download_io_tests.rs"]
mod io_tests;

#[cfg(test)]
mod tests {
    use super::*;
    use std::{io::Write, net::TcpListener};

    fn serve(bytes: Vec<u8>) -> (String, std::thread::JoinHandle<()>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/asset.gz", listener.local_addr().unwrap());
        let worker = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            stream
                .set_read_timeout(Some(Duration::from_secs(5)))
                .unwrap();
            let mut request = [0; 8192];
            let _ = stream.read(&mut request).unwrap();
            write!(
                stream,
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                bytes.len()
            )
            .unwrap();
            let _ = stream.write_all(&bytes);
        });
        (url, worker)
    }

    #[test]
    fn importing_a_transferred_release_reverifies_bytes_and_leaves_no_unclaimed_stage_on_failure() {
        let temp = tempfile::tempdir().unwrap();
        let source = temp.path().join("uploaded.gz");
        let staging = temp.path().join("staging");
        let (trust, offer) = crate::trust::fixture_offer("http://127.0.0.1/not-used".into());
        std::fs::write(&source, include_bytes!("../tests/fixtures/asset.gz")).unwrap();
        let ready = Download::import(offer.clone(), &trust, &source, &staging).unwrap();
        assert_eq!(
            std::fs::read(ready.unpack_cli().unwrap()).unwrap(),
            b"Khor update fixture program\n"
        );
        drop(ready);
        let mut bad = std::fs::read(&source).unwrap();
        bad[0] ^= 1;
        std::fs::write(&source, bad).unwrap();
        assert!(Download::import(offer, &trust, &source, &staging).is_err());
        assert_eq!(std::fs::read_dir(staging).unwrap().count(), 0);
    }

    #[tokio::test]
    async fn receiving_from_a_paired_machine_bounds_and_authenticates_the_original_archive() {
        let staging = tempfile::tempdir().unwrap();
        let bytes = include_bytes!("../tests/fixtures/asset.gz");
        let (trust, offer) = crate::trust::fixture_offer("http://127.0.0.1/not-used".into());
        let ready = Download::receive(offer.clone(), &trust, &mut bytes.as_slice(), staging.path())
            .await
            .unwrap();
        assert_eq!(
            std::fs::read(ready.unpack_cli().unwrap()).unwrap(),
            b"Khor update fixture program\n"
        );
        drop(ready);
        for bad in [&bytes[..bytes.len() - 1], b"bad".as_slice()] {
            assert!(
                Download::receive(offer.clone(), &trust, &mut &bad[..], staging.path())
                    .await
                    .is_err()
            );
            assert_eq!(std::fs::read_dir(staging.path()).unwrap().count(), 0);
        }
    }

    #[tokio::test]
    async fn download_verifies_signed_original_and_cleans_cancelled_or_invalid_staging() {
        let temp = tempfile::tempdir().unwrap();
        let bytes = include_bytes!("../tests/fixtures/asset.gz");
        let (url, server) = serve(bytes.to_vec());
        let (trust, offer) = crate::trust::fixture_offer(url);
        let mut progress = Vec::new();
        let ready = Download::fetch(offer, &trust, temp.path(), |step| progress.push(step))
            .await
            .unwrap();
        server.join().unwrap();
        assert_eq!(
            std::fs::read(ready.unpack_cli().unwrap()).unwrap(),
            b"Khor update fixture program\n"
        );
        assert_eq!(progress.last().unwrap().received, bytes.len() as u64);
        drop(ready);
        assert_eq!(std::fs::read_dir(temp.path()).unwrap().count(), 0);
        for bad in [b"wrong size".to_vec(), vec![b'x'; bytes.len()]] {
            let (url, server) = serve(bad);
            let (trust, offer) = crate::trust::fixture_offer(url);
            assert!(
                Download::fetch(offer, &trust, temp.path(), |_| {})
                    .await
                    .is_err()
            );
            server.join().unwrap();
            assert_eq!(std::fs::read_dir(temp.path()).unwrap().count(), 0);
        }
    }
}

impl Download {
    #[cfg(test)]
    pub(crate) fn fixture() -> Self {
        let (trust, offer) = crate::trust::fixture_offer("http://127.0.0.1/asset.gz".into());
        let directory = PackageStage::new(&offer, &std::env::temp_dir()).unwrap();
        let archive = directory.path().join("asset");
        std::fs::write(&archive, include_bytes!("../tests/fixtures/asset.gz")).unwrap();
        trust
            .verify_file(&archive, &offer.artifact().signature)
            .unwrap();
        Self {
            directory: Arc::new(Stage {
                package: directory,
                _owner: None,
            }),
            archive,
            offer,
        }
    }

    pub fn import(
        offer: Offer,
        trust: &TrustRoot,
        archive: &Path,
        staging: &Path,
    ) -> Result<Self, String> {
        let ready = Self::prepare(offer, trust, staging, None)?;
        let mut input = std::fs::File::open(archive)
            .map_err(|e| e.to_string())?
            .take(ready.offer.artifact().bytes + 1);
        let mut output = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&ready.archive)
            .map_err(|e| e.to_string())?;
        let count = std::io::copy(&mut input, &mut output).map_err(|e| e.to_string())?;
        output.sync_all().map_err(|e| e.to_string())?;
        if count != ready.offer.artifact().bytes {
            return Err("transferred release size differs from its manifest".into());
        }
        drop(output);
        trust.verify_asset(&ready.archive, ready.offer.artifact())?;
        Ok(ready)
    }

    pub async fn receive(
        offer: Offer,
        trust: &TrustRoot,
        reader: &mut (impl tokio::io::AsyncRead + Unpin),
        staging: &Path,
    ) -> Result<Self, String> {
        Self::receive_with_io(offer, trust, reader, staging, TokioIo).await
    }

    pub async fn receive_with_io(
        offer: Offer,
        trust: &TrustRoot,
        reader: &mut (impl tokio::io::AsyncRead + Unpin),
        staging: &Path,
        io: impl DownloadIo,
    ) -> Result<Self, String> {
        use std::io::Write;
        use tokio::io::AsyncReadExt;
        let (verification, staging) = (trust.clone(), staging.to_owned());
        let owner = io.stage_owner()?;
        let ready = io
            .run(move || Self::prepare(offer, &verification, &staging, owner))
            .await?;
        let mut file = ready.writer(&io).await?;
        let mut input = reader.take(ready.offer.artifact().bytes + 1);
        let mut bytes = 0u64;
        let mut buffer = vec![0; 64 * 1024];
        loop {
            let count = input.read(&mut buffer).await.map_err(|e| e.to_string())?;
            if count == 0 {
                break;
            }
            bytes += count as u64;
            let chunk = buffer[..count].to_vec();
            file = io
                .run(move || {
                    file.file.write_all(&chunk).map_err(|e| e.to_string())?;
                    Ok(file)
                })
                .await?;
        }
        let verification = trust.clone();
        io.run(move || {
            file.file.sync_all().map_err(|e| e.to_string())?;
            drop(file);
            if bytes != ready.offer.artifact().bytes {
                return Err("transferred release size differs from its manifest".into());
            }
            verification.verify_asset(&ready.archive, ready.offer.artifact())?;
            Ok(ready)
        })
        .await
    }

    async fn writer(&self, io: &impl DownloadIo) -> Result<ArchiveFile, String> {
        let (archive, stage) = (self.archive.clone(), self.directory.clone());
        io.run(move || {
            let file = std::fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(archive)
                .map_err(|e| e.to_string())?;
            Ok(ArchiveFile {
                file,
                _stage: stage,
            })
        })
        .await
    }

    fn prepare(
        offer: Offer,
        trust: &TrustRoot,
        staging: &Path,
        owner: Option<Box<dyn std::any::Any + Send>>,
    ) -> Result<Self, String> {
        std::fs::create_dir_all(staging).map_err(|e| e.to_string())?;
        if let Err(error) = crate::collect_downloads(staging, trust) {
            eprintln!("update cache maintenance deferred: {error}");
        }
        if khor_runtime::available_space(staging).map_err(|e| e.to_string())?
            < offer.artifact().required_space()?
        {
            return Err("not enough free space to download and install this release".into());
        }
        let directory = PackageStage::new(&offer, staging)?;
        let archive = directory.path().join("asset");
        Ok(Self {
            directory: Arc::new(Stage {
                package: directory,
                _owner: owner.map(std::sync::Mutex::new),
            }),
            archive,
            offer,
        })
    }

    pub async fn fetch(
        offer: Offer,
        trust: &TrustRoot,
        staging: &Path,
        progress: impl FnMut(DownloadProgress),
    ) -> Result<Self, String> {
        Self::fetch_with_io(offer, trust, staging, progress, TokioIo).await
    }

    pub async fn fetch_with_io(
        offer: Offer,
        trust: &TrustRoot,
        staging: &Path,
        mut progress: impl FnMut(DownloadProgress),
        io: impl DownloadIo,
    ) -> Result<Self, String> {
        use std::io::Write;
        let (verification, staging) = (trust.clone(), staging.to_owned());
        let owner = io.stage_owner()?;
        let ready = io
            .run(move || Self::prepare(offer, &verification, &staging, owner))
            .await?;
        let asset = ready.offer.artifact();
        let client = reqwest::Client::builder()
            .connect_timeout(Duration::from_secs(15))
            .timeout(Duration::from_secs(300))
            .user_agent(concat!("khor-update/", env!("CARGO_PKG_VERSION")))
            .build()
            .map_err(|e| e.to_string())?;
        let mut response = client
            .get(&asset.url)
            .send()
            .await
            .map_err(|e| e.to_string())?
            .error_for_status()
            .map_err(|e| e.to_string())?;
        if response
            .content_length()
            .is_some_and(|size| size != asset.bytes)
        {
            return Err("release size does not match its manifest".into());
        }
        let mut file = ready.writer(&io).await?;
        let mut received = 0u64;
        let mut hash = Sha256::new();
        while let Some(chunk) = response.chunk().await.map_err(|e| e.to_string())? {
            received = received
                .checked_add(chunk.len() as u64)
                .ok_or("download size overflow")?;
            if received > asset.bytes {
                return Err("release download exceeds its manifest size".into());
            }
            hash.update(&chunk);
            file = io
                .run(move || {
                    file.file.write_all(&chunk).map_err(|e| e.to_string())?;
                    Ok(file)
                })
                .await?;
            progress(DownloadProgress {
                received,
                total: asset.bytes,
            });
        }
        let verification = trust.clone();
        io.run(move || {
            file.file.sync_all().map_err(|e| e.to_string())?;
            drop(file);
            let asset = ready.offer.artifact();
            if received != asset.bytes || format!("{:x}", hash.finalize()) != asset.sha256.as_str()
            {
                return Err("release download failed its size or checksum verification".into());
            }
            verification.verify_file(&ready.archive, &asset.signature)?;
            Ok(ready)
        })
        .await
    }

    /// Stream the same verified archive without leaving an unowned filesystem
    /// read behind when the caller or its transport stops.
    pub async fn write_to_with_io(
        &self,
        output: &mut (impl tokio::io::AsyncWrite + Unpin),
        io: impl DownloadIo,
    ) -> Result<u64, String> {
        use tokio::io::AsyncWriteExt;
        let (archive, stage) = (self.archive.clone(), self.directory.clone());
        let mut file = io
            .run(move || {
                let file = std::fs::File::open(archive).map_err(|error| error.to_string())?;
                Ok(ArchiveFile {
                    file,
                    _stage: stage,
                })
            })
            .await?;
        let mut bytes = 0u64;
        loop {
            let (next, chunk) = io
                .run(move || {
                    let mut chunk = vec![0; 64 * 1024];
                    let count = file
                        .file
                        .read(&mut chunk)
                        .map_err(|error| error.to_string())?;
                    chunk.truncate(count);
                    Ok((file, chunk))
                })
                .await?;
            file = next;
            if chunk.is_empty() {
                break;
            }
            output
                .write_all(&chunk)
                .await
                .map_err(|error| error.to_string())?;
            bytes += chunk.len() as u64;
        }
        io.run(move || {
            drop(file);
            Ok(bytes)
        })
        .await
    }

    pub fn archive(&self) -> &Path {
        &self.archive
    }
    pub fn offer(&self) -> &Offer {
        &self.offer
    }

    pub fn unpack_cli(&self) -> Result<PathBuf, String> {
        if self.offer.artifact().component != crate::Component::Cli {
            return Err("this asset is not a CLI program".into());
        }
        let program = self
            .directory
            .path()
            .join(if cfg!(windows) { "khor.exe" } else { "khor" });
        let mut decoder = flate2::read::GzDecoder::new(
            std::fs::File::open(&self.archive).map_err(|e| e.to_string())?,
        );
        let mut output = std::fs::OpenOptions::new()
            .create_new(true)
            .write(true)
            .open(&program)
            .map_err(|e| e.to_string())?;
        let expected = self.offer.artifact().unpacked_bytes;
        let count = io::copy(
            &mut std::io::Read::by_ref(&mut decoder).take(expected + 1),
            &mut output,
        )
        .map_err(|e| e.to_string())?;
        if count != expected {
            return Err("unpacked program size does not match its manifest".into());
        }
        output.sync_all().map_err(|e| e.to_string())?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            output
                .set_permissions(std::fs::Permissions::from_mode(0o755))
                .map_err(|e| e.to_string())?;
        }
        Ok(program)
    }
}
