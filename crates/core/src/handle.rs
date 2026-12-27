//! Opens one entry without following it and removes it through that same
//! handle, so that what was checked is what goes. Matters when an administrator
//! cleans folders any program can write to.

use std::ffi::OsString;
use std::fs::{File, OpenOptions};
use std::io;
use std::os::windows::ffi::OsStringExt;
use std::os::windows::fs::OpenOptionsExt;
use std::os::windows::io::{AsRawHandle, FromRawHandle};
use std::path::{Path, PathBuf};

use windows::Wdk::Storage::FileSystem::{
    FILE_ALL_INFORMATION, FileAllInformation, NtQueryInformationFile,
};
use windows::Win32::Foundation::{
    ERROR_INVALID_FUNCTION, ERROR_INVALID_LEVEL, ERROR_INVALID_PARAMETER, ERROR_NOT_SUPPORTED,
    ERROR_SHARING_VIOLATION, HANDLE, STATUS_BUFFER_OVERFLOW, WIN32_ERROR,
};
use windows::Win32::Storage::FileSystem::{
    DELETE, FILE_ACCESS_RIGHTS, FILE_ATTRIBUTE_NORMAL, FILE_ATTRIBUTE_READONLY, FILE_BASIC_INFO,
    FILE_DISPOSITION_FLAG_DELETE, FILE_DISPOSITION_FLAG_IGNORE_READONLY_ATTRIBUTE,
    FILE_DISPOSITION_FLAG_POSIX_SEMANTICS, FILE_DISPOSITION_INFO, FILE_DISPOSITION_INFO_EX,
    FILE_DISPOSITION_INFO_EX_FLAGS, FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT,
    FILE_INFO_BY_HANDLE_CLASS, FILE_LIST_DIRECTORY, FILE_READ_ATTRIBUTES, FILE_SHARE_DELETE,
    FILE_SHARE_MODE, FILE_SHARE_READ, FILE_SHARE_WRITE, FILE_WRITE_ATTRIBUTES, FileBasicInfo,
    FileDispositionInfo, FileDispositionInfoEx, GETFINALPATHNAMEBYHANDLE_FLAGS,
    GetFinalPathNameByHandleW, ReOpenFile, SetFileInformationByHandle,
};
use windows::Win32::System::IO::IO_STATUS_BLOCK;

use crate::folder::{self, Facts, status_error};
use crate::paths::{fold, is_below};

const PATH_CAPACITY: usize = 32 * 1024;

#[derive(Clone, Copy)]
pub(crate) enum Purpose {
    Look,
    /// Other programs may do anything with the folder meanwhile.
    ListFolder,
    /// The folder stays, and no other program can rename or remove it meanwhile.
    EmptyFolder,
    /// Same, and the folder itself goes at the end.
    RemoveFolder,
    RemoveLeaf,
}

/// An entry that is open, whatever happens to its name.
pub(crate) struct Opened(File);

/// An entry whose place on the disk is known.
pub(crate) struct Held {
    pub opened: Opened,
    /// Folded, every link on the way resolved.
    pub real_path: String,
}

/// What only the open entry itself can tell.
pub(crate) struct Identity {
    pub facts: Facts,
    /// Names the file has on its volume.
    pub links: u32,
    /// Unique on its volume.
    pub file_id: u64,
}

impl Purpose {
    fn rights(self) -> (FILE_ACCESS_RIGHTS, FILE_SHARE_MODE) {
        let share_write = FILE_SHARE_READ | FILE_SHARE_WRITE;
        let share_all = share_write | FILE_SHARE_DELETE;
        let look = FILE_READ_ATTRIBUTES;
        match self {
            Purpose::Look => (look, share_all),
            Purpose::ListFolder => (look | FILE_LIST_DIRECTORY, share_all),
            Purpose::EmptyFolder => (look | FILE_LIST_DIRECTORY, share_write),
            Purpose::RemoveFolder => (look | FILE_LIST_DIRECTORY | DELETE, share_write),
            Purpose::RemoveLeaf => (look | DELETE, share_all),
        }
    }
}

impl Held {
    /// Fails when the entry really is outside `boundary`, a folded real path.
    pub(crate) fn open_within(path: &Path, purpose: Purpose, boundary: &str) -> io::Result<Self> {
        let held = Self::open(path, purpose)?;
        if held.real_path != boundary && !is_below(&held.real_path, boundary) {
            return Err(io::ErrorKind::PermissionDenied.into());
        }
        Ok(held)
    }

    pub(crate) fn open(path: &Path, purpose: Purpose) -> io::Result<Self> {
        let opened = Opened::open(path, purpose)?;
        let real_path = fold(&final_path(&opened.0)?);
        Ok(Self { opened, real_path })
    }
}

impl Opened {
    /// A link at the end of `path` is opened itself, not followed.
    pub(crate) fn open(path: &Path, purpose: Purpose) -> io::Result<Self> {
        let (access, share) = purpose.rights();
        OpenOptions::new()
            .access_mode(access.0)
            .share_mode(share.0)
            .custom_flags((FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT).0)
            .open(path)
            .map(Self)
    }

    /// The folder at `path`, or the one a link at its end leads to.
    pub(crate) fn open_target(path: &Path) -> io::Result<Self> {
        let (access, share) = Purpose::ListFolder.rights();
        OpenOptions::new()
            .access_mode(access.0)
            .share_mode(share.0)
            .custom_flags(FILE_FLAG_BACKUP_SEMANTICS.0)
            .open(path)
            .map(Self)
    }

    /// The entry `name` of this folder. No link is followed, so it really is in
    /// here, wherever that is.
    pub(crate) fn entry(&self, name: &[u16], purpose: Purpose) -> io::Result<Self> {
        let (access, share) = purpose.rights();
        folder::open_inside(&self.0, name, access, share).map(Self)
    }

    /// `(names on its volume, file id)` of the file `name` of this folder. Only
    /// to measure: a link put in its place meanwhile may be followed.
    pub(crate) fn names_of(&self, name: &[u16]) -> io::Result<(u32, u64)> {
        match folder::stat_inside(&self.0, name) {
            Ok(found) => Ok((found.NumberOfLinks, found.FileId.cast_unsigned())),
            Err(_) => {
                let identity = self.entry(name, Purpose::Look)?.identity()?;
                Ok((identity.links, identity.file_id))
            }
        }
    }

    /// Whether some program keeps the file at `path` open in a way that stops
    /// its removal.
    pub(crate) fn is_locked(path: &Path) -> bool {
        let error = Self::open(path, Purpose::RemoveLeaf).err();
        error.and_then(|error| error.raw_os_error()) == Some(ERROR_SHARING_VIOLATION.0 as i32)
    }

    /// Calls `on_entry` for everything in this folder.
    pub(crate) fn visit(&self, on_entry: impl FnMut(&[u16], Facts)) -> io::Result<()> {
        folder::visit(&self.0, on_entry)
    }

    pub(crate) fn identity(&self) -> io::Result<Identity> {
        let mut found = FILE_ALL_INFORMATION::default();
        let mut status_block = IO_STATUS_BLOCK::default();
        // SAFETY: the handle is open and synchronous, and the structure carries its size.
        let status = unsafe {
            NtQueryInformationFile(
                HANDLE(self.0.as_raw_handle()),
                &mut status_block,
                (&raw mut found).cast(),
                size_of_val(&found) as u32,
                FileAllInformation,
            )
        };
        // Only the name at the end does not fit.
        if status.is_err() && status != STATUS_BUFFER_OVERFLOW {
            return Err(status_error(status));
        }
        Ok(Identity {
            facts: Facts {
                attributes: found.BasicInformation.FileAttributes,
                size: found.StandardInformation.EndOfFile.cast_unsigned(),
                allocated: found.StandardInformation.AllocationSize.cast_unsigned(),
                created: found.BasicInformation.CreationTime.cast_unsigned(),
                modified: found.BasicInformation.LastWriteTime.cast_unsigned(),
                reparse_tag: 0,
            },
            links: found.StandardInformation.NumberOfLinks,
            file_id: found.InternalInformation.IndexNumber.cast_unsigned(),
        })
    }

    /// Removes the entry, a folder only when it is empty.
    pub(crate) fn remove(&self) -> io::Result<()> {
        let flags = FILE_DISPOSITION_FLAG_DELETE.0
            | FILE_DISPOSITION_FLAG_POSIX_SEMANTICS.0
            | FILE_DISPOSITION_FLAG_IGNORE_READONLY_ATTRIBUTE.0;
        let disposition = FILE_DISPOSITION_INFO_EX { Flags: FILE_DISPOSITION_INFO_EX_FLAGS(flags) };
        match set(&self.0, FileDispositionInfoEx, &disposition) {
            Err(error) if is_unsupported(&error) => self.remove_the_old_way(),
            result => result,
        }
    }

    /// For FAT, exFAT and Windows before 1809. There a read-only entry has to
    /// lose the attribute first, and gets it back when it stays anyway.
    fn remove_the_old_way(&self) -> io::Result<()> {
        let disposition = FILE_DISPOSITION_INFO { DeleteFile: true };
        let result = set(&self.0, FileDispositionInfo, &disposition);
        let attributes = self.identity()?.facts.attributes;
        if result.is_ok() || attributes & FILE_ATTRIBUTE_READONLY.0 == 0 {
            return result;
        }
        self.set_attributes(FILE_ATTRIBUTE_NORMAL.0)?;
        let retried = set(&self.0, FileDispositionInfo, &disposition);
        if retried.is_err() {
            let _ = self.set_attributes(attributes);
        }
        retried
    }

    fn set_attributes(&self, attributes: u32) -> io::Result<()> {
        // SAFETY: the handle is open, and the new one is owned by `writable` alone.
        let writable = unsafe {
            let handle = ReOpenFile(
                HANDLE(self.0.as_raw_handle()),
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
