use std::borrow::Cow;
use std::cmp::Reverse;
use std::fs;
use std::path::Path;
use sysinfo::Disks;

// Keep the extended form for filesystem operations. Only normalize paths when
// matching mount points or composing labels in the XML.
pub(crate) fn path_for_display(path: &Path) -> Cow<'_, Path> {
    #[cfg(windows)]
    {
        use std::path::{Component, PathBuf, Prefix};

        if let Some(Component::Prefix(prefix)) = path.components().next() {
            match prefix.kind() {
                Prefix::VerbatimDisk(_) => {
                    let text = path.to_string_lossy();
                    return Cow::Owned(PathBuf::from(&text[4..]));
                }
                Prefix::VerbatimUNC(..) => {
                    let text = path.to_string_lossy();
                    return Cow::Owned(PathBuf::from(format!(r"\\{}", &text[8..])));
                }
                _ => {}
            }
        }
    }
    Cow::Borrowed(path)
}

/// Retrieves volume information for the given path.
pub fn get_volume_info(root_path: &Path, disks: &Disks) -> (String, u64, u64) {
    let abs_root_path = fs::canonicalize(root_path).unwrap_or_else(|_| root_path.to_path_buf());
    let abs_root_path = path_for_display(&abs_root_path);

    // Collect and sort disks by the depth of their mount points (in descending order)
    let mut disks: Vec<_> = disks.iter().collect();
    disks.sort_by_key(|disk| Reverse(disk.mount_point().components().count()));

    // Find the first matching disk
    for disk in disks {
        let mount_point = path_for_display(disk.mount_point());

        if abs_root_path.starts_with(mount_point.as_ref()) {
            let volume_path = mount_point.to_string_lossy().to_string();
            let volume_size = disk.total_space();
            let free_space = disk.available_space();
            return (volume_path, volume_size, free_space);
        }
    }

    // If no matching disk is found, return defaults
    (
        "/".to_string(),
        0, // volume_size
        0, // free_space
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_get_volume_info_no_disks() {
        let disks = Disks::new().expect("Failed to initialize empty disk list");
        let path = Path::new("/nonexistent");
        let (volume_path, volume_size, free_space) = get_volume_info(path, &disks);

        assert_eq!(volume_path, "/");
        assert_eq!(volume_size, 0);
        assert_eq!(free_space, 0);
    }
}
