//! A seekable DSH snapshot keeps its identity while the source only grows.
//! Decode complete zstd frames incrementally; publish replacements atomically.
use crate::adaptor::transcript_page::FileVersion;
use khor_fslock::FileLockExt;
use serde::{Deserialize, Serialize};
use std::{
    fs::{self, File},
    io::{self, BufRead, BufReader, Read, Seek, SeekFrom, Write},
    path::{Path, PathBuf},
};

const MAX_HISTORY: u64 = 2 * 1024 * 1024 * 1024;
const MAX_WINDOW: u64 = 64 * 1024 * 1024;

#[derive(Clone, Serialize, Deserialize)]
struct Version {
    #[serde(default)]
    format: u8,
    source: FileVersion,
    snapshot: FileVersion,
    #[serde(default)]
    compressed_end: Option<u64>,
    #[serde(default)]
    snapshot_name: Option<String>,
    #[serde(default)]
    source_hash: Option<String>,
    #[serde(default)]
    source_change: Option<String>,
}
struct Decoded {
    compressed_end: Option<u64>,
    append: bool,
}
fn version(path: &Path) -> io::Result<FileVersion> {
    FileVersion::of(&File::open(path)?)
}

/// Opening a vendor history must never deny writes, even briefly. Windows
/// can coalesce journal updates from a writer with a live handle. Without a
/// reliable change stamp, compare content even when time and length match.
fn source_observation(path: &Path) -> io::Result<(FileVersion, Option<String>)> {
    let (file, change) = open_observed_source(path)?;
    Ok((FileVersion::of(&file)?, change))
}

fn open_observed_source(path: &Path) -> io::Result<(File, Option<String>)> {
    let file = File::open(path)?;
    #[cfg(unix)]
    let change = {
        use std::os::unix::fs::MetadataExt;
        let metadata = file.metadata()?;
        Some(format!("{}:{}", metadata.ctime(), metadata.ctime_nsec()))
    };
    #[cfg(not(unix))]
    let change = None;
    Ok((file, change))
}

fn save_version(stamp: &Path, saved: &Version) -> io::Result<()> {
    let mut temp = tempfile::NamedTempFile::new_in(stamp.parent().expect("cache stamp parent"))?;
    serde_json::to_writer(&mut temp, saved)?;
    temp.persist(stamp).map_err(|error| error.error)?;
    Ok(())
}

pub(super) fn snapshot(root: &Path, source: &Path, native: &str) -> io::Result<PathBuf> {
    snapshot_with(root, source, native, |source, previous, before, output| {
        let decoded = decode_frames(source, previous, before, output)?;
        if !decoded.append && output.metadata()?.len() > 0 {
            output.rewind()?;
            let mut header = String::new();
            BufReader::new(output.take(64 * 1024)).read_line(&mut header)?;
            let header: serde_json::Value = serde_json::from_str(&header)?;
            if header["type"] != "session" || header["id"].as_str() != Some(native) {
                return Err(io::Error::other("DSH history identity changed"));
            }
        }
        Ok(decoded)
    })
}

fn incomplete(error: &(dyn std::error::Error + 'static)) -> bool {
    let mut current = Some(error);
    while let Some(error) = current {
        if error
            .downcast_ref::<io::Error>()
            .is_some_and(|error| error.kind() == io::ErrorKind::UnexpectedEof)
        {
            return true;
        }
        current = error.source();
    }
    false
}

/// The marker is a complete-frame and complete-record boundary. An incomplete
/// final frame is retried from its beginning after the next vendor flush.
fn decode_frames(
    source: &Path,
    previous: Option<&Version>,
    before: &FileVersion,
    output: &mut File,
) -> io::Result<Decoded> {
    let previous = previous.filter(|old| {
        old.source.file == before.file
            && old.source.len < before.len
            && old.compressed_end.is_some_and(|at| at <= old.source.len)
    });
    let from = previous.and_then(|old| old.compressed_end).unwrap_or(0);
    let base = previous.map_or(0, |old| old.snapshot.len);
    if base > MAX_HISTORY {
        return Err(io::Error::other("DSH snapshot exceeds the read limit"));
    }
    let mut input = BufReader::new(File::open(source)?);
    input.seek(SeekFrom::Start(from))?;
    let mut compressed_end = from;
    let mut published_bytes = 0;
    while !input.fill_buf()?.is_empty() {
        let mut decoder = match ruzstd::decoding::StreamingDecoder::new_with_max_window_size(
            &mut input, MAX_WINDOW,
        ) {
            Ok(decoder) => decoder,
            Err(error) if incomplete(&error) => break,
            Err(error) => return Err(io::Error::other(error)),
        };
        let started = output.stream_position()?;
        let copied = match io::copy(
            &mut decoder.by_ref().take(MAX_HISTORY + 1 - base - started),
            output,
        ) {
            Ok(bytes) => bytes,
            Err(error) if incomplete(&error) => break,
            Err(error) => return Err(error),
        };
        if base + started + copied > MAX_HISTORY {
            return Err(io::Error::other("DSH history exceeds the read limit"));
        }
        let frame = decoder.into_frame_decoder();
        if (frame.content_size() != 0 && frame.content_size() != copied)
            || (frame.get_checksum_from_data().is_some()
                && frame.get_checksum_from_data() != frame.get_calculated_checksum())
        {
            return Err(io::Error::other("invalid DSH history frame"));
        }
        let end = output.stream_position()?;
        let complete_record = if end == 0 {
            true
        } else {
            output.seek(SeekFrom::End(-1))?;
            let mut last = [0];
            output.read_exact(&mut last)?;
            output.seek(SeekFrom::Start(end))?;
            last == [b'\n']
        };
        if complete_record {
            compressed_end = input.stream_position()?;
            published_bytes = end;
        }
    }
    output.set_len(published_bytes)?;
    output.rewind()?;
    Ok(Decoded {
        compressed_end: Some(compressed_end),
        append: previous.is_some(),
    })
}

/// One sequential scan proves the previous compressed prefix and records the
/// new source digest. Metadata alone cannot distinguish append from overwrite
/// followed by growth. Unchanged sources return before reaching this function.
fn source_hashes(
    path: &Path,
    len: u64,
    prefix: Option<u64>,
) -> io::Result<(Option<String>, String)> {
    crate::read_trace::measure("dsh_prefix_scan", || {
        let mut input = File::open(path)?;
        let mut hasher = blake3::Hasher::new();
        let mut scanned = 0;
        let mut previous = None;
        let mut buffer = [0; 32 * 1024];
        let result = (|| {
            while scanned < len {
                if prefix == Some(scanned) {
                    previous = Some(hasher.finalize().to_hex().to_string());
                }
                let end = prefix.filter(|at| *at > scanned).unwrap_or(len).min(len);
                let count = (end - scanned).min(buffer.len() as u64) as usize;
                let count = input.read(&mut buffer[..count])?;
                if count == 0 {
                    return Err(io::Error::new(
                        io::ErrorKind::UnexpectedEof,
                        "DSH source shrank during prefix validation",
                    ));
                }
                hasher.update(&buffer[..count]);
                scanned += count as u64;
            }
            if prefix == Some(scanned) {
                previous = Some(hasher.finalize().to_hex().to_string());
            }
            Ok((previous, hasher.finalize().to_hex().to_string()))
        })();
        crate::read_trace::bytes("dsh_prefix_scan", scanned);
        result
    })
}

/// Compare on disk without materializing either complete history in memory.
fn append_offset(path: &Path, next: &mut File) -> io::Result<Option<u64>> {
    let mut old = match File::open(path) {
        Ok(file) => file,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error),
    };
    let len = old.metadata()?.len();
    if len > next.metadata()?.len() {
        return Ok(None);
    }
    next.rewind()?;
    let (mut a, mut b) = ([0; 32 * 1024], [0; 32 * 1024]);
    let mut remaining = len;
    while remaining > 0 {
        let count = remaining.min(a.len() as u64) as usize;
        old.read_exact(&mut a[..count])?;
        next.read_exact(&mut b[..count])?;
        if a[..count] != b[..count] {
            return Ok(None);
        }
        remaining -= count as u64;
    }
    Ok(Some(len))
}

fn snapshot_with(
    root: &Path,
    source: &Path,
    native: &str,
    mut decode: impl FnMut(&Path, Option<&Version>, &FileVersion, &mut File) -> io::Result<Decoded>,
) -> io::Result<PathBuf> {
    // A writer can finish a new frame during our prefix scan or decode.
    // Discard the temporary output, release the cache lock, then validate
    // the source afresh once. Never publish an inconsistent generation.
    match snapshot_once(root, source, native, &mut decode) {
        Err(error) if error.kind() == io::ErrorKind::Interrupted => {
            snapshot_once(root, source, native, decode)
        }
        result => result,
    }
}

fn snapshot_once(
    root: &Path,
    source: &Path,
    native: &str,
    decode: impl FnOnce(&Path, Option<&Version>, &FileVersion, &mut File) -> io::Result<Decoded>,
) -> io::Result<PathBuf> {
    let source = source.canonicalize()?;
    let mut hash = blake3::Hasher::new();
    hash.update(source.as_os_str().as_encoded_bytes());
    hash.update(native.as_bytes());
    let dir = root.join(".khor/cache/dsh");
    fs::create_dir_all(&dir)?;
    let key = hash.finalize().to_hex().to_string();
    let mut path = dir.join(format!("{key}.jsonl"));
    let stamp = dir.join(format!("{key}.version"));
    // Other sources have independent gates; no native writer/state lock is held.
    let lock = File::options()
        .write(true)
        .create(true)
        .truncate(false)
        .open(dir.join(format!("{key}.lock")))?;
    lock.khor_lock()?;
    let (before, source_change) = source_observation(&source)?;
    let saved = fs::read(&stamp)
        .ok()
        .and_then(|bytes| serde_json::from_slice::<Version>(&bytes).ok());
    if let Some(name) = saved.as_ref().and_then(|old| old.snapshot_name.as_ref()) {
        // A cache marker is data, never a path supplied by the native source.
        if Path::new(name).file_name().and_then(|part| part.to_str()) == Some(name)
            && name.starts_with(&format!("{key}-"))
            && name.ends_with(".jsonl")
        {
            path = dir.join(name);
        }
    }
    let saved = saved.filter(|old| {
        matches!(old.format, 1 | 2) && version(&path).is_ok_and(|now| now == old.snapshot)
    });
    let same_metadata = saved
        .as_ref()
        .is_some_and(|old| old.source == before && old.source_change == source_change);
    // A missing generation proof never authorizes metadata-only reuse. In
    // particular, equal Windows LastWriteTime/ChangeTime is not such a proof.
    if same_metadata && source_change.is_some() {
        return Ok(path);
    }
    if source_change.is_none() {
        crate::read_trace::timed("dsh_generation_unavailable", || {});
    }
    let growing = saved.as_ref().filter(|old| {
        old.source.file == before.file && old.source.len < before.len && old.source_hash.is_some()
    });
    let (prefix_hash, source_hash) =
        source_hashes(&source, before.len, growing.map(|old| old.source.len))?;
    if let Some(old) = saved
        .as_ref()
        .filter(|old| old.source_hash.as_ref() == Some(&source_hash))
    {
        if source_observation(&source)? != (before.clone(), source_change.clone()) {
            return Err(io::Error::new(
                io::ErrorKind::Interrupted,
                "DSH history changed while validating its snapshot",
            ));
        }
        if !same_metadata {
            save_version(
                &stamp,
                &Version {
                    source: before,
                    source_change,
                    ..old.clone()
                },
            )?;
        }
        return Ok(path);
    }
    let previous = growing.filter(|old| old.source_hash == prefix_hash);
    let mut temp = tempfile::Builder::new()
        .prefix(&format!("{key}-"))
        .suffix(".jsonl")
        .tempfile_in(&dir)?;
    let decoded = decode(&source, previous, &before, temp.as_file_mut())?;
    if source_observation(&source)? != (before.clone(), source_change.clone()) {
        return Err(io::Error::new(
            io::ErrorKind::Interrupted,
            "DSH history changed while preparing its snapshot",
        ));
    }
    let offset = if decoded.append {
        Some(0)
    } else {
        append_offset(&path, temp.as_file_mut())?
    };
    let mut obsolete = None;
    if let Some(offset) = offset {
        temp.as_file_mut().seek(SeekFrom::Start(offset))?;
        if offset < temp.as_file().metadata()?.len() {
            let mut file = File::options().append(true).open(&path)?;
            io::copy(temp.as_file_mut(), &mut file)?;
            file.flush()?;
        }
    } else {
        temp.flush()?;
        if path.try_exists()? {
            // ReplaceFileW can preserve the destination FileID and reject an
            // open reader. Publish a different pathname on every replacement;
            // readers holding the previous file keep its immutable bytes.
            obsolete = Some(path);
            let (file, published) = temp.keep().map_err(|error| error.error)?;
            drop(file);
            path = published;
        } else {
            temp.persist_noclobber(&path).map_err(|error| error.error)?;
        }
    }
    let saved = Version {
        format: 2,
        source: before,
        snapshot: version(&path)?,
        compressed_end: decoded.compressed_end,
        snapshot_name: path
            .file_name()
            .and_then(|name| name.to_str())
            .map(str::to_owned),
        source_hash: Some(source_hash),
        source_change,
    };
    save_version(&stamp, &saved)?;
    // Do not retire the previous pathname before the marker has committed.
    // A Windows reader can deny deletion; its old cache file may remain until
    // normal cache cleanup, but it cannot prevent publication of the new one.
    if let Some(previous) = obsolete {
        let _ = fs::remove_file(previous);
    }
    Ok(path)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn prepare(root: &Path, source: &Path) -> PathBuf {
        snapshot_with(root, source, "fixture", |source, _, _, output| {
            let bytes = fs::read(source)?;
            let complete = bytes
                .iter()
                .rposition(|b| *b == b'\n')
                .map_or(0, |at| at + 1);
            output.write_all(&bytes[..complete])?;
            Ok(Decoded {
                compressed_end: None,
                append: false,
            })
        })
        .unwrap()
    }

    // Standard single-segment zstd frames with raw blocks: no encoder/runtime
    // dependency in the product or the regression fixture.
    fn frame(bytes: &[u8]) -> Vec<u8> {
        let mut out = vec![0x28, 0xb5, 0x2f, 0xfd, 0xa0];
        out.extend_from_slice(&(bytes.len() as u32).to_le_bytes());
        let chunks: Vec<_> = bytes.chunks(128 * 1024).collect();
        for (index, chunk) in chunks.iter().enumerate() {
            let header = ((chunk.len() as u32) << 3) | u32::from(index + 1 == chunks.len());
            out.extend_from_slice(&header.to_le_bytes()[..3]);
            out.extend_from_slice(chunk);
        }
        out
    }
    fn header() -> &'static [u8] {
        b"{\"type\":\"session\",\"id\":\"fixture\"}\n"
    }
    #[test]
    fn streamed_native_history_exceeds_the_old_four_mib_cap_and_only_decodes_new_frames() {
        let root = tempfile::tempdir().unwrap();
        let source = root.path().join("native.zstd");
        let mut text = header().to_vec();
        text.extend_from_slice("a complete synthetic record\n".repeat(180_000).as_bytes());
        fs::write(&source, frame(&text)).unwrap();
        let path = snapshot(root.path(), &source, "fixture").unwrap();
        assert!(version(&path).unwrap().len > 4 * 1024 * 1024);
        let saved: Version =
            serde_json::from_slice(&fs::read(path.with_extension("version")).unwrap()).unwrap();
        let original = version(&path).unwrap();
        let next = frame(b"new tail record\n");
        File::options()
            .append(true)
            .open(&source)
            .unwrap()
            .write_all(&next)
            .unwrap();
        let mut suffix = tempfile::tempfile().unwrap();
        let decoded = decode_frames(
            &source,
            Some(&saved),
            &version(&source).unwrap(),
            &mut suffix,
        )
        .unwrap();
        assert!(decoded.append);
        let mut actual = Vec::new();
        suffix.read_to_end(&mut actual).unwrap();
        assert_eq!(
            actual, b"new tail record\n",
            "the old multi-MiB prefix must not be decoded into the delta"
        );
        snapshot(root.path(), &source, "fixture").unwrap();
        assert_eq!(original.file, version(&path).unwrap().file);
        assert_eq!(version(&path).unwrap().len, text.len() as u64 + 16);
    }
    #[test]
    fn incomplete_native_frame_keeps_the_published_snapshot_then_recovers_once() {
        let root = tempfile::tempdir().unwrap();
        let source = root.path().join("native.zstd");
        fs::write(&source, frame(header())).unwrap();
        let path = snapshot(root.path(), &source, "fixture").unwrap();
        let first = version(&path).unwrap();
        let tail = frame(b"complete after flush\n");
        File::options()
            .append(true)
            .open(&source)
            .unwrap()
            .write_all(&tail[..tail.len() - 3])
            .unwrap();
        snapshot(root.path(), &source, "fixture").unwrap();
        assert_eq!(first, version(&path).unwrap());
        File::options()
            .append(true)
            .open(&source)
            .unwrap()
            .write_all(&tail[tail.len() - 3..])
            .unwrap();
        snapshot(root.path(), &source, "fixture").unwrap();
        assert_eq!(first.file, version(&path).unwrap().file);
        assert_eq!(
            fs::read(&path).unwrap(),
            [header(), b"complete after flush\n"].concat()
        );
        let complete = version(&path).unwrap();
        snapshot(root.path(), &source, "fixture").unwrap();
        assert_eq!(complete, version(&path).unwrap());
    }
    #[test]
    fn source_replacement_truncation_and_wrong_native_identity_remain_visible() {
        let root = tempfile::tempdir().unwrap();
        let source = root.path().join("native.zstd");
        fs::write(&source, frame(&[header(), b"alpha\n"].concat())).unwrap();
        let path = snapshot(root.path(), &source, "fixture").unwrap();
        let first = version(&path).unwrap();
        fs::write(&source, frame(&[header(), b"omega\n"].concat())).unwrap();
        let replaced = snapshot(root.path(), &source, "fixture").unwrap();
        assert_ne!(path, replaced);
        assert_ne!(first.file, version(&replaced).unwrap().file);
        let changed = version(&replaced).unwrap();
        fs::write(&source, frame(header())).unwrap();
        let truncated = snapshot(root.path(), &source, "fixture").unwrap();
        assert_ne!(replaced, truncated);
        assert_ne!(changed.file, version(&truncated).unwrap().file);
        assert_eq!(fs::read(&truncated).unwrap(), header());
        assert_eq!(
            snapshot(root.path(), &source, "fixture").unwrap(),
            truncated
        );
        assert!(snapshot(root.path(), &source, "wrong-native").is_err());
    }
    #[test]
    #[cfg(any(unix, windows))]
    fn a_same_length_rewrite_with_restored_mtime_is_not_unchanged() {
        let root = tempfile::tempdir().unwrap();
        let source = root.path().join("native.zstd");
        fs::write(&source, frame(&[header(), b"alpha\n"].concat())).unwrap();
        let first = snapshot(root.path(), &source, "fixture").unwrap();
        let modified = fs::metadata(&source).unwrap().modified().unwrap();
        fs::write(&source, frame(&[header(), b"omega\n"].concat())).unwrap();
        File::options()
            .write(true)
            .open(&source)
            .unwrap()
            .set_modified(modified)
            .unwrap();
        let replacement = snapshot(root.path(), &source, "fixture").unwrap();
        assert_ne!(first, replacement);
        assert_eq!(
            fs::read(replacement).unwrap(),
            [header(), b"omega\n"].concat()
        );
    }

    #[test]
    #[cfg(windows)]
    fn an_open_writer_cannot_hide_a_same_length_rewrite_behind_a_coalesced_journal() {
        let root = tempfile::tempdir().unwrap();
        let source = root.path().join("native.zstd");
        fs::write(&source, frame(&[header(), b"alpha\n"].concat())).unwrap();
        let first = snapshot(root.path(), &source, "fixture").unwrap();
        let modified = fs::metadata(&source).unwrap().modified().unwrap();
        let mut writer = File::options().write(true).open(&source).unwrap();
        writer
            .write_all(&frame(&[header(), b"omega\n"].concat()))
            .unwrap();
        writer.set_modified(modified).unwrap();
        writer.flush().unwrap();
        assert!(source_observation(&source).unwrap().1.is_none());
        let replacement = snapshot(root.path(), &source, "fixture").unwrap();
        assert_ne!(first, replacement);
        assert_eq!(
            fs::read(&replacement).unwrap(),
            [header(), b"omega\n"].concat()
        );
        let unchanged = snapshot_with(root.path(), &source, "fixture", |_, _, _, _| {
            panic!("equal source bytes were decoded while no generation proof was available")
        })
        .unwrap();
        assert_eq!(replacement, unchanged);
    }

    #[test]
    fn overwriting_a_prefix_then_growing_the_same_source_is_not_an_append() {
        let root = tempfile::tempdir().unwrap();
        let source = root.path().join("native.zstd");
        fs::write(&source, frame(&[header(), b"alpha\n"].concat())).unwrap();
        let first = snapshot(root.path(), &source, "fixture").unwrap();
        let identity = version(&source).unwrap().file;
        let expected = [header(), b"omega\n", b"new frame\n"].concat();
        fs::write(
            &source,
            [
                frame(&[header(), b"omega\n"].concat()),
                frame(b"new frame\n"),
            ]
            .concat(),
        )
        .unwrap();
        assert_eq!(identity, version(&source).unwrap().file);
        let replaced = snapshot(root.path(), &source, "fixture").unwrap();
        assert_ne!(first, replaced);
        assert_eq!(fs::read(&replaced).unwrap(), expected);
        assert_eq!(snapshot(root.path(), &source, "fixture").unwrap(), replaced);
    }

    #[test]
    fn a_record_split_across_complete_frames_is_published_only_at_its_newline() {
        let root = tempfile::tempdir().unwrap();
        let source = root.path().join("native.zstd");
        fs::write(&source, [frame(header()), frame(b"split record")].concat()).unwrap();
        let path = snapshot(root.path(), &source, "fixture").unwrap();
        assert_eq!(fs::read(&path).unwrap(), header());
        File::options()
            .append(true)
            .open(&source)
            .unwrap()
            .write_all(&frame(b" finished\n"))
            .unwrap();
        snapshot(root.path(), &source, "fixture").unwrap();
        assert_eq!(
            fs::read(&path).unwrap(),
            [header(), b"split record finished\n"].concat()
        );
    }
    #[test]
    fn an_old_truncated_snapshot_is_rebuilt_even_when_the_native_source_is_unchanged() {
        let root = tempfile::tempdir().unwrap();
        let source = root.path().join("native.zstd");
        let expected = [header(), b"previously truncated\n"].concat();
        fs::write(&source, frame(&expected)).unwrap();
        let path = snapshot(root.path(), &source, "fixture").unwrap();
        fs::write(&path, header()).unwrap();
        let old = Version {
            format: 0,
            source: version(&source).unwrap(),
            snapshot: version(&path).unwrap(),
            compressed_end: None,
            snapshot_name: None,
            source_hash: None,
            source_change: None,
        };
        fs::write(
            path.with_extension("version"),
            serde_json::to_vec(&old).unwrap(),
        )
        .unwrap();
        let rebuilt = snapshot(root.path(), &source, "fixture").unwrap();
        assert_eq!(fs::read(rebuilt).unwrap(), expected);
    }

    #[test]
    fn unchanged_source_reuses_snapshot_without_decoding_and_append_preserves_identity() {
        let root = tempfile::tempdir().unwrap();
        let source = root.path().join("source");
        fs::write(&source, "first\n").unwrap();
        let path = prepare(root.path(), &source);
        let first = version(&path).unwrap();
        let again = snapshot_with(root.path(), &source, "fixture", |_, _, _, _| {
            panic!("unchanged source decoded")
        })
        .unwrap();
        assert_eq!(path, again);
        assert_eq!(first, version(&again).unwrap());
        fs::write(&source, "first\nsecond\n").unwrap();
        prepare(root.path(), &source);
        let next = version(&path).unwrap();
        assert_eq!(first.file, next.file);
        assert!(next.len > first.len);
        assert_eq!(fs::read_to_string(path).unwrap(), "first\nsecond\n");
    }
    #[test]
    fn replacements_and_truncation_publish_new_files_without_mutating_open_readers() {
        let root = tempfile::tempdir().unwrap();
        let source = root.path().join("source");
        fs::write(&source, "first\n").unwrap();
        let path = prepare(root.path(), &source);
        #[cfg(not(windows))]
        let held = File::open(&path).unwrap();
        #[cfg(windows)]
        let held = {
            use std::os::windows::fs::OpenOptionsExt;
            use windows_sys::Win32::Storage::FileSystem::{FILE_SHARE_READ, FILE_SHARE_WRITE};
            // Simulate a reader which explicitly denies deleting its file.
            File::options()
                .read(true)
                .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE)
                .open(&path)
                .unwrap()
        };
        let first = version(&path).unwrap();
        fs::write(&source, "other\n").unwrap();
        let replacement = prepare(root.path(), &source);
        assert_ne!(path, replacement);
        assert_ne!(first.file, version(&replacement).unwrap().file);
        assert_eq!(fs::read_to_string(&replacement).unwrap(), "other\n");
        use std::io::Read;
        let mut old = String::new();
        (&held).read_to_string(&mut old).unwrap();
        assert_eq!(old, "first\n");
        let replaced = version(&replacement).unwrap();
        fs::write(&source, "x\n").unwrap();
        let truncated = prepare(root.path(), &source);
        assert_ne!(replacement, truncated);
        assert_ne!(replaced.file, version(&truncated).unwrap().file);
        assert_eq!(fs::read_to_string(&truncated).unwrap(), "x\n");
        assert_eq!(prepare(root.path(), &source), truncated);
        let current = version(&truncated).unwrap();
        fs::write(&source, "x\ny\n").unwrap();
        assert_eq!(prepare(root.path(), &source), truncated);
        assert_eq!(current.file, version(&truncated).unwrap().file);
        assert_eq!(fs::read_to_string(&truncated).unwrap(), "x\ny\n");
        // The first reader still holds the initial file across two publications.
        assert_eq!(FileVersion::of(&held).unwrap().len, first.len);
    }
    #[test]
    #[ignore = "remote IO cost probe: run explicitly with --ignored --nocapture"]
    fn report_append_prefix_validation_cost() {
        assert_eq!(
            std::env::var("KHOR_READ_TRACE").as_deref(),
            Ok("1"),
            "enable anonymous byte diagnostics for the cost probe"
        );
        let counters = || {
            crate::read_trace::summary("test")
                .stages
                .into_iter()
                .find(|stage| stage.stage == "dsh_prefix_scan")
                .map(|stage| (stage.total_bytes, stage.byte_events, stage.total_us))
                .unwrap_or_default()
        };
        // Raw blocks and newline RLE bound two compression extremes. The
        // latter measures IO savings, not representative conversation text.
        for bytes in [1024 * 1024, 16 * 1024 * 1024, 64 * 1024 * 1024] {
            for compressed in [false, true] {
                let root = tempfile::tempdir().unwrap();
                let source = root.path().join("cost.zstd");
                let body = if compressed {
                    let mut out = vec![0x28, 0xb5, 0x2f, 0xfd, 0xa0];
                    out.extend_from_slice(&(bytes as u32).to_le_bytes());
                    let mut remaining = bytes;
                    while remaining > 0 {
                        let count = remaining.min(128 * 1024);
                        let block = ((count as u32) << 3) | 2 | u32::from(count == remaining);
                        out.extend_from_slice(&block.to_le_bytes()[..3]);
                        out.push(b'\n');
                        remaining -= count;
                    }
                    out
                } else {
                    frame(&vec![b'\n'; bytes])
                };
                fs::write(&source, [frame(header()), body].concat()).unwrap();
                let first = snapshot(root.path(), &source, "fixture").unwrap();
                let identity = version(&first).unwrap().file;
                for iteration in 0..3 {
                    File::options()
                        .append(true)
                        .open(&source)
                        .unwrap()
                        .write_all(&frame(b"append record\n"))
                        .unwrap();
                    let source_bytes = fs::metadata(&source).unwrap().len();
                    let before = counters();
                    let start = std::time::Instant::now();
                    let next = snapshot(root.path(), &source, "fixture").unwrap();
                    let elapsed_ms = start.elapsed().as_secs_f64() * 1000.0;
                    let after = counters();
                    assert_eq!(after.0 - before.0, source_bytes);
                    assert_eq!(after.1 - before.1, 1);
                    assert_eq!(identity, version(&next).unwrap().file);
                    eprintln!(
                        "{}",
                        serde_json::json!({
                            "probe": "dsh-append-cost", "decoded_base_bytes": bytes,
                            "encoding": if compressed { "rle-extreme" } else { "raw-block" },
                            "iteration": iteration, "source_bytes": source_bytes,
                            "expected_prefix_scan_bytes": source_bytes,
                            "delta_decoded_bytes": 14, "append_snapshot_ms": elapsed_ms
                        })
                    );
                }
            }
        }
    }

    #[test]
    fn a_waiting_snapshot_does_not_block_an_unrelated_session() {
        use std::{sync::mpsc, thread, time::Duration};
        let root = tempfile::tempdir().unwrap();
        let a = root.path().join("source-a");
        let b = root.path().join("source-b");
        fs::write(&a, "a\n").unwrap();
        fs::write(&b, "b\n").unwrap();
        let (entered, ready) = mpsc::channel();
        let (release, blocked) = mpsc::channel();
        let first_root = root.path().to_owned();
        let first = thread::spawn(move || {
            snapshot_with(&first_root, &a, "same-native-id", |_, _, _, output| {
                entered.send(()).unwrap();
                blocked.recv_timeout(Duration::from_secs(10)).unwrap();
                output.write_all(b"a\n")?;
                Ok(Decoded {
                    compressed_end: None,
                    append: false,
                })
            })
            .unwrap()
        });
        ready.recv_timeout(Duration::from_secs(2)).unwrap();
        let (finished, done) = mpsc::channel();
        let second_root = root.path().to_owned();
        let second = thread::spawn(move || {
            let result = snapshot_with(&second_root, &b, "same-native-id", |_, _, _, output| {
                output.write_all(b"b\n")?;
                Ok(Decoded {
                    compressed_end: None,
                    append: false,
                })
            });
            finished.send(result.is_ok()).unwrap();
        });
        let independent = done.recv_timeout(Duration::from_secs(2)).unwrap_or(false);
        release.send(()).unwrap();
        first.join().unwrap();
        second.join().unwrap();
        assert!(
            independent,
            "unrelated DSH profiles/sessions shared a snapshot lock"
        );
    }

    #[test]
    fn incomplete_tail_is_not_published_and_identical_decoded_bytes_do_not_reset() {
        let root = tempfile::tempdir().unwrap();
        let source = root.path().join("source");
        fs::write(&source, "first\n").unwrap();
        let path = prepare(root.path(), &source);
        let first = version(&path).unwrap();
        fs::write(&source, "first\npartial").unwrap();
        prepare(root.path(), &source);
        assert_eq!(first, version(&path).unwrap());
        fs::write(&source, "first\npartial\n").unwrap();
        prepare(root.path(), &source);
        assert_eq!(first.file, version(&path).unwrap().file);
        assert_eq!(fs::read_to_string(path).unwrap(), "first\npartial\n");
    }

    #[test]
    fn one_concurrent_append_is_revalidated_before_returning_a_dsh_snapshot() {
        let root = tempfile::tempdir().unwrap();
        let source = root.path().join("native.zstd");
        fs::write(&source, frame(header())).unwrap();
        let original = snapshot(root.path(), &source, "fixture").unwrap();
        fs::OpenOptions::new()
            .append(true)
            .open(&source)
            .unwrap()
            .write_all(&frame(b"first\n"))
            .unwrap();
        let mut calls = 0;
        let current = snapshot_with(
            root.path(),
            &source,
            "fixture",
            |path, old, before, output| {
                calls += 1;
                let decoded = decode_frames(path, old, before, output)?;
                if calls == 1 {
                    fs::OpenOptions::new()
                        .append(true)
                        .open(path)?
                        .write_all(&frame(b"second\n"))?;
                }
                Ok(decoded)
            },
        )
        .expect("a single append during snapshot preparation must recover");
        assert_eq!(calls, 2);
        assert_eq!(current, original);
        let mut expected = header().to_vec();
        expected.extend_from_slice(b"first\nsecond\n");
        assert_eq!(fs::read(current).unwrap(), expected);
    }

    #[test]
    fn repeated_dsh_changes_are_bounded_and_never_publish_a_racing_snapshot() {
        let root = tempfile::tempdir().unwrap();
        let source = root.path().join("native.zstd");
        fs::write(&source, frame(header())).unwrap();
        let mut calls = 0;
        let result = snapshot_with(
            root.path(),
            &source,
            "fixture",
            |path, old, before, output| {
                calls += 1;
                assert!(calls <= 2);
                let decoded = decode_frames(path, old, before, output)?;
                fs::OpenOptions::new()
                    .append(true)
                    .open(path)?
                    .write_all(&frame(b"moving\n"))?;
                Ok(decoded)
            },
        );
        assert!(result.is_err());
        assert_eq!(calls, 2);
        let directory = root.path().join(".khor/cache/dsh");
        assert!(fs::read_dir(directory).unwrap().all(|file| {
            let name = file.unwrap().file_name();
            name.to_string_lossy().ends_with(".lock")
        }));
    }

    #[cfg(windows)]
    #[test]
    fn a_dsh_observer_never_blocks_the_native_writer() {
        let root = tempfile::tempdir().unwrap();
        let source = root.path().join("native.zstd");
        fs::write(&source, frame(header())).unwrap();
        let (reader, _) = open_observed_source(&source).unwrap();
        let mut writer = File::options()
            .append(true)
            .open(&source)
            .expect("DSH observation must share writes with the native process");
        writer.write_all(&frame(b"new message\n")).unwrap();
        drop(reader);
        drop(writer);
        let current = snapshot(root.path(), &source, "fixture").unwrap();
        assert_eq!(
            fs::read(current).unwrap(),
            [header(), b"new message\n"].concat()
        );
    }
}
