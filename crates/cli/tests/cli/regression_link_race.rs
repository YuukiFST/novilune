//! Another program swaps a folder for a junction in the middle of a cleaning.
//!
//! An opportunistic lock makes the moment exact: Windows holds the cleaner
//! back while it opens the bait, until this test lets go of it.

use std::ffi::c_void;
use std::fs::{self, File, OpenOptions};
use std::io;
use std::os::windows::ffi::OsStrExt;
use std::os::windows::fs::OpenOptionsExt;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::path::Path;
use std::process::Stdio;
use std::ptr::{null, null_mut};

use crate::sandbox::{LOCAL, Sandbox};

const READ_AND_DELETE: u32 = 0x8001_0000;
const SHARE_ALL: u32 = 0x7;
const OVERLAPPED_FLAG: u32 = 0x4000_0000;
const BACKUP_SEMANTICS: u32 = 0x0200_0000;
const OPEN_REPARSE_POINT: u32 = 0x0020_0000;
const REQUEST_FILTER_OPLOCK: u32 = 0x0009_005C;
const SET_REPARSE_POINT: u32 = 0x0009_00A4;
const MOUNT_POINT: u32 = 0xA000_0003;
const RENAME_INFO: i32 = 3;
const IO_PENDING: i32 = 997;
const TIMEOUT_MS: u32 = 30_000;

#[repr(C)]
struct Overlapped {
    internal: [usize; 2],
    offset: u64,
    event: *mut c_void,
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn CreateEventW(
        security: *const c_void,
        manual: i32,
        initial: i32,
        name: *const u16,
    ) -> *mut c_void;
    fn WaitForSingleObject(handle: *mut c_void, milliseconds: u32) -> u32;
    fn SetFileInformationByHandle(
        file: *mut c_void,
        class: i32,
        value: *const c_void,
        bytes: u32,
    ) -> i32;
    fn DeviceIoControl(
        device: *mut c_void,
        code: u32,
        input: *const c_void,
        input_bytes: u32,
        output: *mut c_void,
        output_bytes: u32,
        returned: *mut u32,
        overlapped: *mut Overlapped,
    ) -> i32;
}

struct Bait {
    file: File,
    touched: OwnedHandle,
    // Windows writes here until the lock breaks.
    _request: Box<Overlapped>,
}

impl Bait {
    fn set(path: &Path) -> Self {
        let file = OpenOptions::new()
            .access_mode(READ_AND_DELETE)
            .share_mode(SHARE_ALL)
            .custom_flags(OVERLAPPED_FLAG)
            .open(path)
            .unwrap();
        // SAFETY: a new event is owned by `touched` alone; the request lives in
        // the box for as long as the file is open.
        unsafe {
            let event = CreateEventW(null(), 1, 0, null());
            assert!(!event.is_null());
            let mut request = Box::new(Overlapped { internal: [0; 2], offset: 0, event });
            let done = DeviceIoControl(
                file.as_raw_handle(),
                REQUEST_FILTER_OPLOCK,
                null(),
                0,
                null_mut(),
                0,
                null_mut(),
                &mut *request,
            );
            let error = io::Error::last_os_error();
            assert!(done == 0 && error.raw_os_error() == Some(IO_PENDING), "{error}");
            Self { file, touched: OwnedHandle::from_raw_handle(event), _request: request }
        }
    }

    fn wait_until_touched(&self) {
        // SAFETY: the event is open.
        let waited = unsafe { WaitForSingleObject(self.touched.as_raw_handle(), TIMEOUT_MS) };
        assert_eq!(waited, 0, "the cleaner never opened the bait");
    }

    /// Through the handle: opening the file by its path would wait for the lock.
    fn move_to(&self, path: &Path) {
        let name: Vec<u8> = path.as_os_str().encode_wide().flat_map(u16::to_le_bytes).collect();
        // FILE_RENAME_INFO: no replacing, no root folder, then length and name.
        let mut info = vec![0u8; 16];
        info.extend((name.len() as u32).to_le_bytes());
        info.extend(name);
        info.extend([0, 0]);
        // SAFETY: the buffer holds the structure and carries its size.
        let done = unsafe {
            SetFileInformationByHandle(
                self.file.as_raw_handle(),
                RENAME_INFO,
                info.as_ptr().cast(),
                info.len() as u32,
            )
        };
        assert!(done != 0, "{}", io::Error::last_os_error());
    }
}

/// Turns the empty folder `folder` itself into a junction to `target`.
fn turn_into_junction(folder: &Path, target: &Path) {
    let shown: Vec<u16> = target.as_os_str().encode_wide().collect();
    let target: Vec<u16> = r"\??\".encode_utf16().chain(shown.iter().copied()).collect();
    let (target_bytes, shown_bytes) = (target.len() as u16 * 2, shown.len() as u16 * 2);
    let mut data = MOUNT_POINT.to_le_bytes().to_vec();
    let lengths =
        [8 + target_bytes + 2 + shown_bytes + 2, 0, 0, target_bytes, target_bytes + 2, shown_bytes];
    let words = lengths.into_iter().chain(target).chain([0]).chain(shown).chain([0]);
    data.extend(words.flat_map(u16::to_le_bytes));

    let folder = OpenOptions::new()
        .write(true)
        .custom_flags(BACKUP_SEMANTICS | OPEN_REPARSE_POINT)
        .open(folder)
        .unwrap();
    let mut returned = 0;
    // SAFETY: the buffer holds a mount point and carries its size.
    let done = unsafe {
        DeviceIoControl(
            folder.as_raw_handle(),
            SET_REPARSE_POINT,
            data.as_ptr().cast(),
            data.len() as u32,
            null_mut(),
            0,
            &mut returned,
            null_mut(),
        )
    };
    assert!(done != 0, "{}", io::Error::last_os_error());
}

#[test]
fn a_folder_swapped_for_a_junction_does_not_lead_outside() {
    let sandbox = Sandbox::new();
    let package = format!("{LOCAL}/npm-cache/_cacache/package");
    let bait_path = sandbox.file(&format!("{package}/1-bait"), 1);
    let file = sandbox.file(&format!("{package}/2-file"), 1);
    let outside = sandbox.file("D/outside/2-file", 1);

    let bait = Bait::set(&bait_path);
    let cleaning = sandbox
        .command(&["clean", "--yes", "--only", "dev/npm"])
        .stdout(Stdio::null())
        .spawn()
        .unwrap();
    bait.wait_until_touched();
    // The folder was listed and checked; now it becomes something else.
    fs::remove_file(file).unwrap();
    bait.move_to(&sandbox.path("D/bait"));
    turn_into_junction(&sandbox.path(&package), outside.parent().unwrap());
    drop(bait);
    cleaning.wait_with_output().unwrap();

    assert!(outside.exists());
}
