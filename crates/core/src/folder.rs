//! An open folder: its listing, and its entries opened by name from it.
//!
//! Opening an entry relative to its folder skips the walk down the whole path,
//! and no link swapped in along that path can lead anywhere else.

use std::cell::Cell;
use std::ffi::{OsString, c_void};
use std::fs::File;
use std::io;
use std::mem::offset_of;
use std::os::windows::ffi::OsStringExt;
use std::os::windows::io::{AsRawHandle, FromRawHandle};
use std::ptr::NonNull;
use std::sync::LazyLock;

use windows::Wdk::Foundation::OBJECT_ATTRIBUTES;
use windows::Wdk::Storage::FileSystem::{
    FILE_FULL_DIR_INFORMATION, FILE_INFORMATION_CLASS, FILE_OPEN, FILE_OPEN_FOR_BACKUP_INTENT,
    FILE_OPEN_REPARSE_POINT, FILE_STAT_INFORMATION, FILE_SYNCHRONOUS_IO_NONALERT,
    FileFullDirectoryInformation, FileStatInformation, NtCreateFile, NtQueryDirectoryFile,
};
use windows::Win32::Foundation::{
    HANDLE, NTSTATUS, OBJ_CASE_INSENSITIVE, RtlNtStatusToDosError, STATUS_NO_MORE_FILES,
    STATUS_NO_SUCH_FILE, UNICODE_STRING,
};
use windows::Win32::Storage::FileSystem::{
    FILE_ACCESS_RIGHTS, FILE_FLAGS_AND_ATTRIBUTES, FILE_SHARE_MODE, SYNCHRONIZE,
};
use windows::Win32::System::IO::IO_STATUS_BLOCK;
use windows::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress};
use windows::core::{s, w};

use crate::walk::{ATTRIBUTE_DIRECTORY, ATTRIBUTE_REPARSE_POINT};

/// In `u64` because Windows aligns the entries to 8 bytes.
const BUFFER_WORDS: usize = 64 * 1024 / 8;
/// Set in the tag of links, but not in that of cloud or compressed files.
const TAG_IS_NAME_SURROGATE: u32 = 0x2000_0000;

/// What Windows tells about one entry.
#[derive(Clone, Copy)]
pub(crate) struct Facts {
    pub attributes: u32,
    pub size: u64,
    /// Space the content takes on the disk.
    pub allocated: u64,
    /// Both in the 100 ns units of Windows, since 1601.
    pub created: u64,
    pub modified: u64,
    /// Zero when asked of an open file.
    pub reparse_tag: u32,
}

impl Facts {
    pub(crate) fn is_dir(&self) -> bool {
        self.attributes & ATTRIBUTE_DIRECTORY != 0
    }

    /// Anything that is not plainly its own content, cloud files included.
    pub(crate) fn is_link(&self) -> bool {
        self.attributes & ATTRIBUTE_REPARSE_POINT != 0
    }

    /// Links that stand for another place: junctions, symbolic links.
    pub(crate) fn leads_elsewhere(&self) -> bool {
        self.is_link() && self.reparse_tag & TAG_IS_NAME_SURROGATE != 0
    }
}

/// Calls `ask` with the entry `name` of the open folder `folder`.
fn with_entry<R>(
    folder: &File,
    name: &[u16],
    ask: impl FnOnce(&OBJECT_ATTRIBUTES) -> io::Result<R>,
) -> io::Result<R> {
    // A damaged disk may hold names that would mean a path or a stream here.
    let is_plain = !name.iter().any(|unit| (*b"\\/:").map(u16::from).contains(unit));
    let bytes = u16::try_from(size_of_val(name)).ok().filter(|_| is_plain && !name.is_empty());
    let Some(bytes) = bytes else {
        return Err(io::ErrorKind::InvalidFilename.into());
    };
    let name = UNICODE_STRING {
        Length: bytes,
        MaximumLength: bytes,
        Buffer: windows::core::PWSTR(name.as_ptr().cast_mut()),
    };
    let attributes = OBJECT_ATTRIBUTES {
        Length: size_of::<OBJECT_ATTRIBUTES>() as u32,
        RootDirectory: HANDLE(folder.as_raw_handle()),
        ObjectName: &raw const name,
        Attributes: OBJ_CASE_INSENSITIVE,
        ..Default::default()
    };
    ask(&attributes)
}

/// Opens the entry `name` of the open folder `folder`, never through a link.
pub(crate) fn open_inside(
    folder: &File,
    name: &[u16],
    access: FILE_ACCESS_RIGHTS,
    share: FILE_SHARE_MODE,
) -> io::Result<File> {
    with_entry(folder, name, |attributes| {
        let mut handle = HANDLE::default();
        let mut status_block = IO_STATUS_BLOCK::default();
        // SAFETY: every pointer is to a local that outlives the call, and Windows
        // only reads the name. A new handle is owned by the returned file alone.
        unsafe {
            let status = NtCreateFile(
                &mut handle,
                access | SYNCHRONIZE,
                attributes,
                &mut status_block,
                None,
                FILE_FLAGS_AND_ATTRIBUTES(0),
                share,
                FILE_OPEN,
                FILE_SYNCHRONOUS_IO_NONALERT
                    | FILE_OPEN_FOR_BACKUP_INTENT
                    | FILE_OPEN_REPARSE_POINT,
                None,
                0,
            );
            if status.is_err() {
                return Err(status_error(status));
            }
            Ok(File::from_raw_handle(handle.0))
        }
    })
}

type QueryByName = unsafe extern "system" fn(
    *const OBJECT_ATTRIBUTES,
    *mut IO_STATUS_BLOCK,
    *mut c_void,
    u32,
    FILE_INFORMATION_CLASS,
) -> NTSTATUS;

/// `NtQueryInformationByName`, looked up because the first versions of
/// Windows 10 lack it and would not start a program that links to it.
static QUERY_BY_NAME: LazyLock<Option<QueryByName>> = LazyLock::new(|| {
    // SAFETY: ntdll is loaded in every process and never leaves it, and the
    // function has this signature since it exists.
    unsafe {
        let ntdll = GetModuleHandleW(w!("ntdll.dll")).ok()?;
        let query = GetProcAddress(ntdll, s!("NtQueryInformationByName"))?;
        Some(std::mem::transmute::<unsafe extern "system" fn() -> isize, QueryByName>(query))
    }
});

/// Asks about the entry `name` of the open folder `folder` without opening it,
/// which takes one call instead of three. Fails where the file system or the
/// version of Windows does not know the question.
pub(crate) fn stat_inside(folder: &File, name: &[u16]) -> io::Result<FILE_STAT_INFORMATION> {
    let query = (*QUERY_BY_NAME).ok_or(io::ErrorKind::Unsupported)?;
    with_entry(folder, name, |attributes| {
        let mut found = FILE_STAT_INFORMATION::default();
        let mut status_block = IO_STATUS_BLOCK::default();
        // SAFETY: every pointer is to a local that outlives the call, and the
        // structure is the one the class takes and carries its size.
        let status = unsafe {
            query(
                attributes,
                &mut status_block,
                (&raw mut found).cast(),
                size_of_val(&found) as u32,
                FileStatInformation,
            )
        };
        if status.is_err() { Err(status_error(status)) } else { Ok(found) }
    })
}

/// Calls `on_entry` for everything in `folder`, from the start.
pub(crate) fn visit(folder: &File, mut on_entry: impl FnMut(&[u16], Facts)) -> io::Result<()> {
    thread_local! {
        static SPARE: Cell<Vec<u64>> = const { Cell::new(Vec::new()) };
    }
    let mut buffer = SPARE.take();
    buffer.resize(BUFFER_WORDS, 0);
    let mut is_first = true;
    let result = loop {
        let mut status_block = IO_STATUS_BLOCK::default();
        // SAFETY: the handle is open and synchronous, so nothing is written
        // after the call, and the buffer carries its size.
        let status = unsafe {
            NtQueryDirectoryFile(
                HANDLE(folder.as_raw_handle()),
                None,
                None,
                None,
                &mut status_block,
                buffer.as_mut_ptr().cast(),
                size_of_val(buffer.as_slice()) as u32,
                FileFullDirectoryInformation,
                false,
                None,
                is_first,
            )
        };
        if status == STATUS_NO_MORE_FILES || (is_first && status == STATUS_NO_SUCH_FILE) {
            break Ok(());
        }
        if status.is_err() {
            break Err(status_error(status));
        }
        is_first = false;
        // SAFETY: Windows just filled the buffer with a chain of entries.
        unsafe { each_entry(NonNull::from(buffer.as_slice()).cast(), &mut on_entry) };
    };
    SPARE.set(buffer);
    result
}

/// # Safety
/// `first` starts a chain of [`FILE_FULL_DIR_INFORMATION`] written by Windows.
unsafe fn each_entry(first: NonNull<u8>, on_entry: &mut impl FnMut(&[u16], Facts)) {
    let mut at = first.as_ptr().cast_const();
    loop {
        // SAFETY: `at` is an aligned entry of the chain, its name follows it,
        // and `NextEntryOffset` leads to the next one or is zero.
        unsafe {
            let entry = at.cast::<FILE_FULL_DIR_INFORMATION>();
            let name = at.add(offset_of!(FILE_FULL_DIR_INFORMATION, FileName)).cast::<u16>();
            let name = std::slice::from_raw_parts(name, (*entry).FileNameLength as usize / 2);
            if name != [u16::from(b'.')] && name != [u16::from(b'.'); 2] {
                let facts = Facts {
                    attributes: (*entry).FileAttributes,
                    size: (*entry).EndOfFile.cast_unsigned(),
                    allocated: (*entry).AllocationSize.cast_unsigned(),
                    created: (*entry).CreationTime.cast_unsigned(),
                    modified: (*entry).LastWriteTime.cast_unsigned(),
                    // For a reparse point this field carries its tag instead.
                    reparse_tag: (*entry).EaSize,
                };
                on_entry(name, facts);
            }
            if (*entry).NextEntryOffset == 0 {
                return;
            }
            at = at.add((*entry).NextEntryOffset as usize);
        }
    }
}

pub(crate) fn status_error(status: NTSTATUS) -> io::Error {
    // SAFETY: only translates a number.
    let code = unsafe { RtlNtStatusToDosError(status) };
    io::Error::from_raw_os_error(code.cast_signed())
}

pub(crate) fn text(name: &[u16]) -> String {
    OsString::from_wide(name).to_string_lossy().into_owned()
}

/// Whether `name` is one of `known`, which are lowercase and plain ASCII.
pub(crate) fn is_one_of(name: &[u16], known: &[&str]) -> bool {
    let is_same = |unit: &u16, byte: u8| {
        u8::try_from(*unit).is_ok_and(|unit| unit.eq_ignore_ascii_case(&byte))
    };
    known.iter().any(|known| {
        known.len() == name.len()
            && name.iter().zip(known.bytes()).all(|(unit, byte)| is_same(unit, byte))
    })
}
