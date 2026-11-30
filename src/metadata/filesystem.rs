use std::path::Path;

use super::model::FileAttributes;

#[cfg(windows)]
pub fn read_attributes(path: &Path) -> std::io::Result<(bool, bool, bool)> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Storage::FileSystem::{
        FILE_ATTRIBUTE_ARCHIVE, FILE_ATTRIBUTE_HIDDEN, FILE_ATTRIBUTE_READONLY, GetFileAttributesW,
    };

    let mut wide: Vec<u16> = path.as_os_str().encode_wide().collect();
    wide.push(0);
    let attributes = unsafe { GetFileAttributesW(wide.as_ptr()) };
    if attributes == u32::MAX {
        return Err(std::io::Error::last_os_error());
    }
    Ok((
        attributes & FILE_ATTRIBUTE_READONLY != 0,
        attributes & FILE_ATTRIBUTE_HIDDEN != 0,
        attributes & FILE_ATTRIBUTE_ARCHIVE != 0,
    ))
}

#[cfg(not(windows))]
pub fn read_attributes(path: &Path) -> std::io::Result<(bool, bool, bool)> {
    let metadata = std::fs::metadata(path)?;
    Ok((metadata.permissions().readonly(), false, false))
}

#[cfg(windows)]
pub fn apply_attributes(path: &Path, desired: FileAttributes) -> std::io::Result<()> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Storage::FileSystem::{
        FILE_ATTRIBUTE_ARCHIVE, FILE_ATTRIBUTE_HIDDEN, FILE_ATTRIBUTE_READONLY, GetFileAttributesW,
        SetFileAttributesW,
    };

    let mut wide: Vec<u16> = path.as_os_str().encode_wide().collect();
    wide.push(0);
    let mut attributes = unsafe { GetFileAttributesW(wide.as_ptr()) };
    if attributes == u32::MAX {
        return Err(std::io::Error::last_os_error());
    }

    attributes &= !(FILE_ATTRIBUTE_READONLY | FILE_ATTRIBUTE_HIDDEN | FILE_ATTRIBUTE_ARCHIVE);
    if desired.readonly {
        attributes |= FILE_ATTRIBUTE_READONLY;
    }
    if desired.hidden {
        attributes |= FILE_ATTRIBUTE_HIDDEN;
    }
    if desired.archive {
        attributes |= FILE_ATTRIBUTE_ARCHIVE;
    }

    let result = unsafe { SetFileAttributesW(wide.as_ptr(), attributes) };
    if result == 0 {
        return Err(std::io::Error::last_os_error());
    }
    Ok(())
}

#[cfg(not(windows))]
pub fn apply_attributes(path: &Path, desired: FileAttributes) -> std::io::Result<()> {
    let mut permissions = std::fs::metadata(path)?.permissions();
    permissions.set_readonly(desired.readonly);
    std::fs::set_permissions(path, permissions)
}

#[cfg(windows)]
pub fn clear_readonly(path: &Path) -> std::io::Result<()> {
    let (readonly, hidden, archive) = read_attributes(path)?;
    if readonly {
        apply_attributes(
            path,
            FileAttributes {
                readonly: false,
                hidden,
                archive,
            },
        )?;
    }
    Ok(())
}

#[cfg(not(windows))]
pub fn clear_readonly(path: &Path) -> std::io::Result<()> {
    let mut permissions = std::fs::metadata(path)?.permissions();
    if permissions.readonly() {
        permissions.set_readonly(false);
        std::fs::set_permissions(path, permissions)?;
    }
    Ok(())
}

#[cfg(windows)]
pub fn restore_creation_time(path: &Path, created: std::time::SystemTime) -> std::io::Result<()> {
    use std::os::windows::fs::OpenOptionsExt;
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::Foundation::FILETIME;
    use windows_sys::Win32::Storage::FileSystem::{FILE_WRITE_ATTRIBUTES, SetFileTime};

    let value = super::util::system_time_to_filetime(created);
    let file_time = FILETIME {
        dwLowDateTime: value as u32,
        dwHighDateTime: (value >> 32) as u32,
    };
    let file = std::fs::OpenOptions::new()
        .access_mode(FILE_WRITE_ATTRIBUTES)
        .open(path)?;
    let result = unsafe {
        SetFileTime(
            file.as_raw_handle() as windows_sys::Win32::Foundation::HANDLE,
            &file_time,
            std::ptr::null(),
            std::ptr::null(),
        )
    };
    if result == 0 {
        return Err(std::io::Error::last_os_error());
    }
    Ok(())
}

#[cfg(not(windows))]
pub fn restore_creation_time(_path: &Path, _created: std::time::SystemTime) -> std::io::Result<()> {
    Ok(())
}
