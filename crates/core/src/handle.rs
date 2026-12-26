//! Opens one entry without following it and removes it through that same
//! handle, so that what was checked is what goes. Matters when an administrator
//! cleans folders any program can write to.

use std::ffi::OsString;
use std::fs::{File, Metadata, OpenOptions};
use std::io;
use std::os::windows::ffi::OsStringExt;
use std::os::windows::fs::{MetadataExt, OpenOptionsExt};
use std::os::windows::io::{AsRawHandle, FromRawHandle};
use std::path::{Path, PathBuf};

use windows::Win32::Foundation::{
    ERROR_INVALID_FUNCTION, ERROR_INVALID_LEVEL, ERROR_INVALID_PARAMETER, ERROR_NOT_SUPPORTED,
    HANDLE, WIN32_ERROR,
};
use windows::Win32::Storage::FileSystem::{
    BY_HANDLE_FILE_INFORMATION, DELETE, FILE_ATTRIBUTE_NORMAL, FILE_ATTRIBUTE_READONLY,
    FILE_BASIC_INFO, FILE_DISPOSITION_FLAG_DELETE, FILE_DISPOSITION_FLAG_IGNORE_READONLY_ATTRIBUTE,
    FILE_DISPOSITION_FLAG_POSIX_SEMANTICS, FILE_DISPOSITION_INFO, FILE_DISPOSITION_INFO_EX,
    FILE_DISPOSITION_INFO_EX_FLAGS, FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT,
    FILE_INFO_BY_HANDLE_CLASS, FILE_LIST_DIRECTORY, FILE_READ_ATTRIBUTES, FILE_SHARE_DELETE,
    FILE_SHARE_READ, FILE_SHARE_WRITE, FILE_WRITE_ATTRIBUTES, FileBasicInfo, FileDispositionInfo,
    FileDispositionInfoEx, GETFINALPATHNAMEBYHANDLE_FLAGS, GetFileInformationByHandle,
    GetFinalPathNameByHandleW, ReOpenFile, SetFileInformationByHandle,
};

use crate::paths::{fold, is_below};
use crate::walk::is_link;

const PATH_CAPACITY: usize = 32 * 1024;

#[derive(Clone, Copy)]
pub(crate) enum Purpose {
    Look,
    /// The folder stays, and no other program can rename or remove it meanwhile.
    EmptyFolder,
    /// Same, and the folder itself goes at the end.
    RemoveFolder,
    RemoveLeaf,
}

pub(crate) struct Held {
    file: File,
    /// Folded, every link on the way resolved.
    pub real_path: String,
}

/// The names of one file on its volume.
pub(crate) struct Links {
    pub count: u32,
    pub file_id: (u32, u64),
}

fn open(path: &Path, purpose: Purpose) -> io::Result<File> {
    let share_write = FILE_SHARE_READ | FILE_SHARE_WRITE;
    let share_all = share_write | FILE_SHARE_DELETE;
    let look = FILE_READ_ATTRIBUTES;
    let (access, share) = match purpose {
        Purpose::Look => (look, share_all),
        Purpose::EmptyFolder => (look | FILE_LIST_DIRECTORY, share_write),
        Purpose::RemoveFolder => (look | FILE_LIST_DIRECTORY | DELETE, share_write),
        Purpose::RemoveLeaf => (look | DELETE, share_all),
    };
    OpenOptions::new()
        .access_mode(access.0)
        .share_mode(share.0)
        .custom_flags((FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT).0)
        .open(path)
}

impl Held {
    pub(crate) fn open(path: &Path, purpose: Purpose) -> io::Result<Self> {
        let file = open(path, purpose)?;
        let real_path = fold(&final_path(&file)?);
        Ok(Self { file, real_path })
    }

    /// Fails when the entry really is outside `boundary`, a folded real path.
    pub(crate) fn open_within(path: &Path, purpose: Purpose, boundary: &str) -> io::Result<Self> {
        let held = Self::open(path, purpose)?;
        if held.real_path != boundary && !is_below(&held.real_path, boundary) {
            return Err(io::ErrorKind::PermissionDenied.into());
        }
        Ok(held)
    }

    pub(crate) fn metadata(&self) -> io::Result<Metadata> {
        self.file.metadata()
    }

    pub(crate) fn has_other_names(&self) -> bool {
        links(&self.file).is_ok_and(|links| links.count > 1)
    }

    /// Removes the entry, a folder only when it is empty.
    pub(crate) fn remove(&self) -> io::Result<()> {
        let flags = FILE_DISPOSITION_FLAG_DELETE.0
            | FILE_DISPOSITION_FLAG_POSIX_SEMANTICS.0
            | FILE_DISPOSITION_FLAG_IGNORE_READONLY_ATTRIBUTE.0;
        let disposition = FILE_DISPOSITION_INFO_EX { Flags: FILE_DISPOSITION_INFO_EX_FLAGS(flags) };
        match set(&self.file, FileDispositionInfoEx, &disposition) {
            Err(error) if is_unsupported(&error) => self.remove_the_old_way(),
            result => result,
        }
    }

    /// For FAT, exFAT and Windows before 1809. There a read-only entry has to
    /// lose the attribute first, and gets it back when it stays anyway.
    fn remove_the_old_way(&self) -> io::Result<()> {
        let disposition = FILE_DISPOSITION_INFO { DeleteFile: true };
        let result = set(&self.file, FileDispositionInfo, &disposition);
        let attributes = self.metadata()?.file_attributes();
        if result.is_ok() || attributes & FILE_ATTRIBUTE_READONLY.0 == 0 {
            return result;
        }
        self.set_attributes(FILE_ATTRIBUTE_NORMAL.0)?;
        let retried = set(&self.file, FileDispositionInfo, &disposition);
        if retried.is_err() {
            let _ = self.set_attributes(attributes);
        }
        retried
    }

    fn set_attributes(&self, attributes: u32) -> io::Result<()> {
        // SAFETY: the handle is open, and the new one is owned by `writable` alone.
        let writable = unsafe {
            let handle = ReOpenFile(
                HANDLE(self.file.as_raw_handle()),
                FILE_WRITE_ATTRIBUTES.0,
                FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
                FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT,
            )
            .map_err(|error| system_error(&error))?;
            File::from_raw_handle(handle.0)
        };
        // Times of zero stay as they are.
        let basic = FILE_BASIC_INFO { FileAttributes: attributes, ..Default::default() };
        set(&writable, FileBasicInfo, &basic)
    }
}

/// How many names the file at `path` has.
pub(crate) fn links_of(path: &Path) -> io::Result<Links> {
    links(&open(path, Purpose::Look)?)
}

/// Whether the entry is a link, asked of the entry itself.
pub(crate) fn leads_elsewhere(held: &Held) -> io::Result<bool> {
    held.metadata().map(|metadata| is_link(&metadata))
}

fn links(file: &File) -> io::Result<Links> {
    let mut found = BY_HANDLE_FILE_INFORMATION::default();
    // SAFETY: the handle is open and the out pointer is valid.
    unsafe { GetFileInformationByHandle(HANDLE(file.as_raw_handle()), &mut found) }
        .map_err(|error| system_error(&error))?;
    let index = (u64::from(found.nFileIndexHigh) << 32) | u64::from(found.nFileIndexLow);
    Ok(Links { count: found.nNumberOfLinks, file_id: (found.dwVolumeSerialNumber, index) })
}

fn set<T>(file: &File, class: FILE_INFO_BY_HANDLE_CLASS, value: &T) -> io::Result<()> {
    let handle = HANDLE(file.as_raw_handle());
    // SAFETY: every caller pairs `class` with the structure it takes, and the
    // size passed is the size of that structure.
    unsafe {
        SetFileInformationByHandle(handle, class, (&raw const *value).cast(), size_of::<T>() as u32)
    }
    .map_err(|error| system_error(&error))
}

/// With the plain Win32 code, which is what `io::ErrorKind` is derived from.
fn system_error(error: &windows::core::Error) -> io::Error {
    match WIN32_ERROR::from_error(error) {
        Some(code) => io::Error::from_raw_os_error(code.0 as i32),
        None => io::Error::other(error.message()),
    }
}

fn is_unsupported(error: &io::Error) -> bool {
    [ERROR_INVALID_FUNCTION, ERROR_INVALID_LEVEL, ERROR_INVALID_PARAMETER, ERROR_NOT_SUPPORTED]
        .iter()
        .any(|code| error.raw_os_error() == Some(code.0 as i32))
}

fn final_path(file: &File) -> io::Result<PathBuf> {
    let handle = HANDLE(file.as_raw_handle());
    let flags = GETFINALPATHNAMEBYHANDLE_FLAGS(0);
    let mut buffer = vec![0u16; 512];
    loop {
        // SAFETY: the handle stays open for the call and the slice carries its size.
        let length = unsafe { GetFinalPathNameByHandleW(handle, &mut buffer, flags) } as usize;
        if length == 0 {
            return Err(io::Error::last_os_error());
        }
        if length < buffer.len() {
            return Ok(PathBuf::from(OsString::from_wide(&buffer[..length])));
        }
        if buffer.len() == PATH_CAPACITY {
            return Err(io::ErrorKind::InvalidFilename.into());
        }
        buffer.resize(PATH_CAPACITY, 0);
    }
}
