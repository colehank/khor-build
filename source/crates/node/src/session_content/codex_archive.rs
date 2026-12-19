//! A packed Codex rollout is an immutable source. The ordinary paged history
//! reader needs a seekable file; materialize it once, outside the vendor store.
use crate::adaptor::codex;
use khor_fslock::FileLockExt;
use std::{
    fs::{self, File},
    io::{self, BufRead, BufReader, Read, Seek},
    path::{Path, PathBuf},
    time::UNIX_EPOCH,
};

const MAX_HISTORY: u64 = 2 * 1024 * 1024 * 1024;
const CACHE_BYTES: u64 = MAX_HISTORY + 512 * 1024 * 1024;

fn version(path: &Path, native: &str) -> io::Result<String> {
    let meta = path.symlink_metadata()?;
    if !meta.is_file() || meta.len() > MAX_HISTORY {
        return Err(io::Error::other("invalid compressed rollout"));
    }
    let modified = meta
        .modified()?
        .duration_since(UNIX_EPOCH)
        .map_err(io::Error::other)?;
    let mut hash = blake3::Hasher::new();
    hash.update(native.as_bytes());
    hash.update(path.as_os_str().as_encoded_bytes());
    hash.update(&meta.len().to_le_bytes());
    hash.update(&modified.as_nanos().to_le_bytes());
    Ok(hash.finalize().to_hex().to_string())
}

pub(super) fn snapshot(root: &Path, path: &Path, native: &str) -> io::Result<PathBuf> {
    let key = version(path, native)?;
    let dir = root.join(".khor/cache/codex-history");
    let target = dir.join(format!("{key}.jsonl"));
    if target.is_file() {
        return Ok(target);
    }
    fs::create_dir_all(&dir)?;
    // Limit concurrent expansion across GUI/daemon processes. A failed or
    // interrupted decoder must never leave a usable partial history.
    let lock = File::options()
        .write(true)
        .create(true)
        .truncate(false)
        .open(dir.join("cache.lock"))?;
    lock.khor_lock()?;
    if target.is_file() {
        return Ok(target);
    }
    let mut temp = tempfile::NamedTempFile::new_in(&dir)?;
    let mut input = BufReader::new(File::open(path)?);
    let mut size = 0u64;
    while !input.fill_buf()?.is_empty() {
        let mut decoder =
            ruzstd::decoding::StreamingDecoder::new(&mut input).map_err(io::Error::other)?;
        let copied = io::copy(
            &mut decoder.by_ref().take(MAX_HISTORY + 1 - size),
            &mut temp,
        )?;
        size += copied;
        if size > MAX_HISTORY {
            return Err(io::Error::other(
                "compressed history exceeds the read limit",
            ));
        }
        let frame = decoder.into_frame_decoder();
        if (frame.content_size() != 0 && frame.content_size() != copied)
            || (frame.get_checksum_from_data().is_some()
                && frame.get_checksum_from_data() != frame.get_calculated_checksum())
        {
            return Err(io::Error::other("invalid compressed rollout frame"));
        }
    }
    temp.as_file_mut().rewind()?;
    let mut header = String::new();
    BufReader::new(temp.as_file().take(1024 * 1024)).read_line(&mut header)?;
    if !codex::matches_header(&header, native) || version(path, native)? != key {
        return Err(io::Error::other("compressed rollout identity changed"));
    }
    trim(&dir, CACHE_BYTES - size)?;
    temp.persist(&target).map_err(|error| error.error)?;
    Ok(target)
}

/// Retain only a bounded set of complete, regenerable snapshots. Never remove
/// an input, lock file or a concurrently written temporary file.
fn trim(dir: &Path, mut remaining: u64) -> io::Result<()> {
    let mut entries = Vec::new();
    for entry in fs::read_dir(dir)? {
        let path = entry?.path();
        if path.extension().is_some_and(|ext| ext == "jsonl")
            && path
                .file_stem()
                .and_then(|name| name.to_str())
                .is_some_and(|s| s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit()))
        {
            let meta = path.symlink_metadata()?;
            if meta.is_file() {
                entries.push((meta.modified()?, meta.len(), path));
            }
        }
    }
    entries.sort_by_key(|(time, _, _)| std::cmp::Reverse(*time));
    for (index, (_, size, path)) in entries.into_iter().enumerate() {
        if index < 63 && size <= remaining {
            remaining -= size;
        } else {
            fs::remove_file(path)?;
        }
    }
    Ok(())
}
