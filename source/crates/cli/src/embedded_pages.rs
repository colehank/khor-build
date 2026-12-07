//! Linux can drop the CLI's private mappings of bytes that have been staged.

/// # Safety
/// The slice must be an immutable byte array compiled into this executable.
#[cfg(target_os = "linux")]
pub(super) unsafe fn release(bytes: &'static [u8]) {
    use std::fs;
    use std::os::unix::fs::MetadataExt;

    // SAFETY: sysconf has no pointer arguments.
    let Ok(page) = usize::try_from(unsafe { libc::sysconf(libc::_SC_PAGESIZE) }) else {
        return;
    };
    if page == 0 {
        return;
    }
    let base = bytes.as_ptr().addr();
    let Some(start) = base.checked_next_multiple_of(page) else {
        return;
    };
    let Some(end) = base.checked_add(bytes.len()) else {
        return;
    };
    let end = end / page * page;
    if start >= end {
        return;
    }

    let (Ok(executable), Ok(maps)) = (
        fs::metadata("/proc/self/exe"),
        fs::read_to_string("/proc/self/maps"),
    ) else {
        return;
    };
    if !maps.lines().any(|line| {
        let mut fields = line.split_ascii_whitespace();
        let (Some(addresses), Some("r--p"), Some(_offset), Some(device), Some(inode)) = (
            fields.next(),
            fields.next(),
            fields.next(),
            fields.next(),
            fields.next(),
        ) else {
            return false;
        };
        let (Some((major, minor)), Some((first, last))) =
            (device.split_once(':'), addresses.split_once('-'))
        else {
            return false;
        };
        inode.parse() == Ok(executable.ino())
            && u32::from_str_radix(major, 16) == Ok(libc::major(executable.dev()))
            && u32::from_str_radix(minor, 16) == Ok(libc::minor(executable.dev()))
            && usize::from_str_radix(first, 16).is_ok_and(|first| first <= start)
            && usize::from_str_radix(last, 16).is_ok_and(|last| end <= last)
    }) {
        return;
    }

    // SAFETY: the caller supplies immutable bytes compiled into the executable.
    // Procfs confirms our executable backs this private, read-only range. Only
    // whole pages inside the slice are advised, so later faults read the same
    // bytes and a neighboring mapping or allocation cannot be discarded.
    unsafe {
        libc::madvise(
            bytes.as_ptr().add(start - base).cast_mut().cast(),
            end - start,
            libc::MADV_DONTNEED,
        );
    }
}

#[cfg(not(target_os = "linux"))]
pub(super) unsafe fn release(_bytes: &'static [u8]) {}
