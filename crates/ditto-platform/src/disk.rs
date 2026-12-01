//! The free space of a disk, for files that are fetched over the network.

use std::path::Path;

/// How many bytes this user can still write to the disk that `folder` is on. `None` when the
/// system does not say; what does not fit then shows when it is written.
pub fn free_space(folder: &Path) -> Option<u64> {
    imp::free_space(folder)
}

#[cfg(unix)]
mod imp {
    use std::path::Path;

    pub fn free_space(folder: &Path) -> Option<u64> {
        let stat = rustix::fs::statvfs(folder).ok()?;
        Some(stat.f_bavail.saturating_mul(stat.f_frsize))
    }
}

#[cfg(windows)]
mod imp {
    use std::os::windows::ffi::OsStrExt;
    use std::path::Path;

    use windows_sys::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;

    pub fn free_space(folder: &Path) -> Option<u64> {
        let path: Vec<u16> = folder.as_os_str().encode_wide().chain(std::iter::once(0)).collect();
        let mut available = 0u64;
        // SAFETY: the path ends in a NUL, and the one pointer that is not null points to a u64.
        let done = unsafe { GetDiskFreeSpaceExW(path.as_ptr(), &mut available, std::ptr::null_mut(), std::ptr::null_mut()) };
        (done != 0).then_some(available)
    }
}

#[cfg(not(any(unix, windows)))]
mod imp {
    pub fn free_space(_folder: &std::path::Path) -> Option<u64> {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_disk_of_a_folder_has_some_space_and_one_that_is_not_there_has_no_answer() {
        let here = Path::new(env!("CARGO_MANIFEST_DIR"));
        let free = free_space(here).expect("the system knows");
        // Building this took more than a megabyte, and no disk has more than 16 EiB.
        assert!(free > 1 << 20, "{free} bytes free");
        assert!(free < u64::MAX / 2, "{free} bytes free");
        assert_eq!(free_space(&here.join("no such folder")), None);
    }
}
