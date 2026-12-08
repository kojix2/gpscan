use std::fs::Metadata;
use std::io;
#[cfg(target_os = "linux")]
use std::os::linux::fs::MetadataExt;
#[cfg(any(target_os = "freebsd", target_os = "macos"))]
use std::os::unix::fs::MetadataExt;
#[cfg(target_os = "windows")]
use std::os::windows::io::AsRawHandle;
use std::path::Path;

pub type PathIdentity = (u64, u64);

pub trait MetadataExtOps {
    fn device_id(&self) -> u64;
    fn inode_number(&self) -> u64;
    fn file_size(&self, apparent: bool) -> u64;
}

#[cfg(not(target_os = "windows"))]
pub fn path_identity(_path: &Path, metadata: &Metadata) -> io::Result<Option<PathIdentity>> {
    let identity = (metadata.device_id(), metadata.inode_number());
    Ok((identity != (0, 0)).then_some(identity))
}

#[cfg(target_os = "windows")]
pub fn path_identity(path: &Path, _metadata: &Metadata) -> io::Result<Option<PathIdentity>> {
    use std::fs::OpenOptions;
    use std::os::windows::fs::OpenOptionsExt;
    use windows_sys::Win32::Storage::FileSystem::{
        GetFileInformationByHandle, BY_HANDLE_FILE_INFORMATION, FILE_FLAG_BACKUP_SEMANTICS,
        FILE_READ_ATTRIBUTES, FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE,
    };

    let file = OpenOptions::new()
        .access_mode(FILE_READ_ATTRIBUTES)
        .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE)
        .custom_flags(FILE_FLAG_BACKUP_SEMANTICS)
        .open(path)?;
    let mut info = BY_HANDLE_FILE_INFORMATION::default();
    let ok = unsafe { GetFileInformationByHandle(file.as_raw_handle(), &mut info) };
    if ok == 0 {
        return Err(io::Error::last_os_error());
    }

    let file_index = ((info.nFileIndexHigh as u64) << 32) | info.nFileIndexLow as u64;
    let identity = (info.dwVolumeSerialNumber as u64, file_index);
    Ok((identity != (0, 0)).then_some(identity))
}

pub fn file_identity(path: &Path, metadata: &Metadata) -> io::Result<Option<PathIdentity>> {
    path_identity(path, metadata)
}

pub fn path_device_id(path: &Path, metadata: &Metadata) -> io::Result<Option<u64>> {
    Ok(path_identity(path, metadata)?
        .map(|(device_id, _)| device_id)
        .or_else(|| {
            let device_id = metadata.device_id();
            (device_id != 0).then_some(device_id)
        }))
}

pub fn replace_file(from: &Path, to: &Path) -> io::Result<()> {
    commit_output_file(from, to, true)
}

#[cfg(not(target_os = "windows"))]
pub(crate) fn commit_output_file(from: &Path, to: &Path, _allow_replace: bool) -> io::Result<()> {
    // Keep the existing Unix behavior until there is a portable no-replace move.
    std::fs::rename(from, to)
}

#[cfg(target_os = "windows")]
pub(crate) fn commit_output_file(from: &Path, to: &Path, allow_replace: bool) -> io::Result<()> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Storage::FileSystem::{MoveFileExW, MOVEFILE_REPLACE_EXISTING};

    fn wide_null(path: &Path) -> io::Result<Vec<u16>> {
        let mut wide: Vec<_> = path.as_os_str().encode_wide().collect();
        if wide.contains(&0) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "Path contains a NUL character",
            ));
        }
        wide.push(0);
        Ok(wide)
    }

    let from = wide_null(from)?;
    let to = wide_null(to)?;
    let flags = if allow_replace {
        MOVEFILE_REPLACE_EXISTING
    } else {
        0
    };
    let ok = unsafe { MoveFileExW(from.as_ptr(), to.as_ptr(), flags) };
    if ok == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

#[cfg(target_os = "linux")]
impl MetadataExtOps for Metadata {
    fn device_id(&self) -> u64 {
        self.st_dev()
    }

    fn inode_number(&self) -> u64 {
        self.st_ino()
    }

    fn file_size(&self, apparent: bool) -> u64 {
        if apparent {
            self.st_size()
        } else {
            self.st_blocks() * 512
        }
    }
}

#[cfg(any(target_os = "macos", target_os = "freebsd"))]
impl MetadataExtOps for Metadata {
    fn device_id(&self) -> u64 {
        self.dev()
    }

    fn inode_number(&self) -> u64 {
        self.ino()
    }

    fn file_size(&self, apparent: bool) -> u64 {
        if apparent {
            self.size()
        } else {
            self.blocks() * 512
        }
    }
}

#[cfg(target_os = "windows")]
impl MetadataExtOps for Metadata {
    fn device_id(&self) -> u64 {
        // `std::os::windows::fs::MetadataExt::volume_serial_number()` is still unstable.
        // Use `file_identity` when stable file identity is needed.
        0
    }

    fn inode_number(&self) -> u64 {
        // `std::os::windows::fs::MetadataExt::file_index()` is still unstable.
        // Use `file_identity` when stable file identity is needed.
        0
    }

    fn file_size(&self, apparent: bool) -> u64 {
        if apparent {
            self.len()
        } else {
            // Calculate physical size by rounding up to cluster size
            // Default cluster size is 4KB for most modern Windows systems
            let cluster_size = 4096u64;
            self.len().div_ceil(cluster_size) * cluster_size
        }
    }
}
