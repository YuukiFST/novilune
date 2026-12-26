//! Thin safe wrappers over the Win32 calls the engine needs.

use std::ffi::{OsStr, OsString};
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::path::{Path, PathBuf};

use windows::Win32::Foundation::{CloseHandle, ERROR_CANCELLED, ERROR_SUCCESS, HANDLE};
use windows::Win32::Security::{
    AdjustTokenPrivileges, GetTokenInformation, LUID_AND_ATTRIBUTES, LookupPrivilegeValueW,
    SE_BACKUP_NAME, SE_PRIVILEGE_ENABLED, SE_RESTORE_NAME, TOKEN_ADJUST_PRIVILEGES,
    TOKEN_ELEVATION, TOKEN_PRIVILEGES, TOKEN_PRIVILEGES_ATTRIBUTES, TOKEN_QUERY, TokenElevation,
};
use windows::Win32::Storage::FileSystem::{GetDiskFreeSpaceExW, GetDriveTypeW, GetLogicalDrives};
use windows::Win32::System::Com::CoTaskMemFree;
use windows::Win32::System::Diagnostics::ToolHelp::{
    CREATE_TOOLHELP_SNAPSHOT_FLAGS, CreateToolhelp32Snapshot, MODULEENTRY32W, Module32FirstW,
    Module32NextW, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPMODULE,
    TH32CS_SNAPPROCESS,
};
use windows::Win32::System::ProcessStatus::{ENUM_PAGE_FILE_INFORMATION, EnumPageFilesW};
use windows::Win32::System::Registry::{
    HKEY, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, KEY_READ, RRF_RT_REG_SZ, RegCloseKey,
    RegEnumKeyExW, RegGetValueW, RegOpenKeyExW,
};
use windows::Win32::System::SystemInformation::GetSystemWindowsDirectoryW;
use windows::Win32::System::Threading::{
    GetCurrentProcess, OpenProcess, OpenProcessToken, PROCESS_NAME_WIN32,
    PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW,
};
use windows::Win32::UI::Shell::{
    FOLDERID_Desktop, FOLDERID_Documents, FOLDERID_Downloads, FOLDERID_Music, FOLDERID_Pictures,
    FOLDERID_ProgramData, FOLDERID_ProgramFiles, FOLDERID_ProgramFilesX86, FOLDERID_Videos,
    KF_FLAG_DEFAULT, SEE_MASK_FLAG_NO_UI, SHELLEXECUTEINFOW, SHERB_NOCONFIRMATION,
    SHERB_NOPROGRESSUI, SHERB_NOSOUND, SHEmptyRecycleBinW, SHGetKnownFolderPath, SHQUERYRBINFO,
    SHQueryRecycleBinW, ShellExecuteExW,
};
use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
use windows::core::{BOOL, GUID, HRESULT, PCWSTR, PWSTR, w};

const DRIVE_FIXED: u32 = 3;
const PATH_CAPACITY: usize = 32 * 1024;

fn wide(text: impl AsRef<OsStr>) -> Vec<u16> {
    text.as_ref().encode_wide().chain([0]).collect()
}

fn until_nul(buffer: &[u16]) -> OsString {
    let end = buffer.iter().position(|&unit| unit == 0).unwrap_or(buffer.len());
    OsString::from_wide(&buffer[..end])
}

struct OwnedHandle(HANDLE);

impl Drop for OwnedHandle {
    fn drop(&mut self) {
        // SAFETY: the handle came from a successful open and is closed once.
        let _ = unsafe { CloseHandle(self.0) };
    }
}

pub(crate) fn fixed_drives() -> Vec<PathBuf> {
    // SAFETY: no arguments, returns a bitmask.
    let mask = unsafe { GetLogicalDrives() };
    (0..26u8)
        .filter(|index| mask & (1 << index) != 0)
        .map(|index| format!("{}:\\", char::from(b'A' + index)))
        .filter(|root| {
            let root = wide(root);
            // SAFETY: `root` is NUL-terminated and outlives the call.
            unsafe { GetDriveTypeW(PCWSTR(root.as_ptr())) == DRIVE_FIXED }
        })
        .map(PathBuf::from)
        .filter(|root| disk_space(root).is_ok())
        .collect()
}

/// `(free to this user, total)`.
pub(crate) fn disk_space(path: &Path) -> windows::core::Result<(u64, u64)> {
    let path = wide(path);
    let (mut free, mut total) = (0, 0);
    // SAFETY: `path` is NUL-terminated and the out pointers are valid.
    unsafe {
        GetDiskFreeSpaceExW(PCWSTR(path.as_ptr()), Some(&mut free), Some(&mut total), None)?;
    }
    Ok((free, total))
}

/// Desktop, Documents, Downloads, Pictures, Music and Videos, wherever the
/// user (or OneDrive) moved them.
pub(crate) fn personal_folders() -> Vec<PathBuf> {
    [
        FOLDERID_Desktop,
        FOLDERID_Documents,
        FOLDERID_Downloads,
        FOLDERID_Pictures,
        FOLDERID_Music,
        FOLDERID_Videos,
    ]
    .iter()
    .filter_map(known_folder)
    .collect()
}

fn known_folder(id: &GUID) -> Option<PathBuf> {
    // SAFETY: on success the shell returns a NUL-terminated string that the
    // caller frees with CoTaskMemFree.
    unsafe {
        let raw = SHGetKnownFolderPath(id, KF_FLAG_DEFAULT, None).ok()?;
        let path = OsString::from_wide(raw.as_wide());
        CoTaskMemFree(Some(raw.0 as *const _));
        Some(PathBuf::from(path))
    }
}

pub(crate) struct MachineFolders {
    pub windows: PathBuf,
    pub program_data: PathBuf,
    pub program_files: PathBuf,
    pub program_files_x86: PathBuf,
}

/// Asked of Windows and not of the environment, which the program that started
/// this one controls.
pub(crate) fn machine_folders() -> Option<MachineFolders> {
    let program_files = known_folder(&FOLDERID_ProgramFiles)?;
    Some(MachineFolders {
        windows: windows_folder()?,
        program_data: known_folder(&FOLDERID_ProgramData)?,
        program_files_x86: known_folder(&FOLDERID_ProgramFilesX86)
            .unwrap_or_else(|| program_files.clone()),
        program_files,
    })
}

pub(crate) fn windows_folder() -> Option<PathBuf> {
    let mut buffer = [0u16; 512];
    // SAFETY: the slice carries its size.
    let length = unsafe { GetSystemWindowsDirectoryW(Some(&mut buffer)) } as usize;
    (1..buffer.len()).contains(&length).then(|| PathBuf::from(until_nul(&buffer)))
}

#[derive(Clone, Copy)]
pub(crate) enum Hive {
    CurrentUser,
    LocalMachine,
}

impl Hive {
    fn key(self) -> HKEY {
        match self {
            Hive::CurrentUser => HKEY_CURRENT_USER,
            Hive::LocalMachine => HKEY_LOCAL_MACHINE,
        }
    }
}

pub(crate) fn registry_string(hive: Hive, key: &str, value: &str) -> Option<String> {
    let (key, value) = (wide(key), wide(value));
    let mut buffer = vec![0u16; 1024];
    let mut bytes = (buffer.len() * 2) as u32;
    // SAFETY: the names are NUL-terminated and `bytes` is the size of `buffer`.
    let status = unsafe {
        RegGetValueW(
            hive.key(),
            PCWSTR(key.as_ptr()),
            PCWSTR(value.as_ptr()),
            RRF_RT_REG_SZ,
            None,
            Some(buffer.as_mut_ptr().cast()),
            Some(&mut bytes),
        )
    };
    (status == ERROR_SUCCESS).then(|| until_nul(&buffer).to_string_lossy().into_owned())
}

pub(crate) fn registry_subkeys(hive: Hive, key: &str) -> Vec<String> {
    let key = wide(key);
    let mut opened = HKEY::default();
    let mut names = Vec::new();
    // SAFETY: `opened` is used only after a successful open and closed once;
    // `length` holds the capacity of `name` before each call.
    unsafe {
        let status = RegOpenKeyExW(hive.key(), PCWSTR(key.as_ptr()), None, KEY_READ, &mut opened);
        if status != ERROR_SUCCESS {
            return names;
        }
        for index in 0.. {
            let mut name = [0u16; 256];
            let mut length = name.len() as u32;
            let status = RegEnumKeyExW(
                opened,
                index,
                Some(PWSTR(name.as_mut_ptr())),
                &mut length,
                None,
                None,
                None,
                None,
            );
            if status != ERROR_SUCCESS {
                break;
            }
            names.push(until_nul(&name).to_string_lossy().into_owned());
        }
        let _ = RegCloseKey(opened);
    }
    names
}

fn snapshot(flags: CREATE_TOOLHELP_SNAPSHOT_FLAGS, pid: u32) -> Option<OwnedHandle> {
    // SAFETY: plain value arguments; the wrapper owns the handle.
    unsafe { CreateToolhelp32Snapshot(flags, pid) }.ok().map(OwnedHandle)
}

/// `(pid, executable name)` of every process.
pub(crate) fn processes() -> Vec<(u32, String)> {
    let mut found = Vec::new();
    let Some(snapshot) = snapshot(TH32CS_SNAPPROCESS, 0) else {
        return found;
    };
    let mut entry =
        PROCESSENTRY32W { dwSize: size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
    // SAFETY: `entry.dwSize` is set and the snapshot handle is open.
    unsafe {
        let mut more = Process32FirstW(snapshot.0, &mut entry);
        while more.is_ok() {
            let name = until_nul(&entry.szExeFile).to_string_lossy().into_owned();
            found.push((entry.th32ProcessID, name));
            more = Process32NextW(snapshot.0, &mut entry);
        }
    }
    found
}

/// Executable and loaded libraries of a process, `None` when it cannot be read.
pub(crate) fn module_paths(pid: u32) -> Option<Vec<PathBuf>> {
    let snapshot = snapshot(TH32CS_SNAPMODULE, pid)?;
    let mut entry =
        MODULEENTRY32W { dwSize: size_of::<MODULEENTRY32W>() as u32, ..Default::default() };
    let mut found = Vec::new();
    // SAFETY: `entry.dwSize` is set and the snapshot handle is open.
    unsafe {
        let mut more = Module32FirstW(snapshot.0, &mut entry);
        while more.is_ok() {
            found.push(PathBuf::from(until_nul(&entry.szExePath)));
            more = Module32NextW(snapshot.0, &mut entry);
        }
    }
    Some(found)
}

pub(crate) fn token_is_elevated() -> bool {
    let mut token = HANDLE::default();
    let mut elevation = TOKEN_ELEVATION::default();
    let mut length = 0;
    // SAFETY: the out buffer is a TOKEN_ELEVATION of the declared size.
    unsafe {
        if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token).is_err() {
            return false;
        }
        let token = OwnedHandle(token);
        GetTokenInformation(
            token.0,
            TokenElevation,
            Some((&raw mut elevation).cast()),
            size_of::<TOKEN_ELEVATION>() as u32,
            &mut length,
        )
        .is_ok()
            && elevation.TokenIsElevated != 0
    }
}

/// While it lives, file permissions do not stop this process from listing and
/// removing, as with a backup program. Does nothing for a regular user.
pub(crate) struct BackupPrivileges(());

impl BackupPrivileges {
    pub(crate) fn enable() -> Self {
        set_backup_privileges(SE_PRIVILEGE_ENABLED);
        Self(())
    }
}

impl Drop for BackupPrivileges {
    fn drop(&mut self) {
        set_backup_privileges(TOKEN_PRIVILEGES_ATTRIBUTES(0));
    }
}

fn set_backup_privileges(attributes: TOKEN_PRIVILEGES_ATTRIBUTES) {
    let mut token = HANDLE::default();
    // SAFETY: the out pointers are valid, the names are NUL-terminated and
    // `wanted` declares the one entry it holds.
    unsafe {
        let access = TOKEN_ADJUST_PRIVILEGES | TOKEN_QUERY;
        if OpenProcessToken(GetCurrentProcess(), access, &mut token).is_err() {
            return;
        }
        let token = OwnedHandle(token);
        for name in [SE_BACKUP_NAME, SE_RESTORE_NAME] {
            let mut privilege =
                LUID_AND_ATTRIBUTES { Attributes: attributes, ..Default::default() };
            if LookupPrivilegeValueW(None, name, &mut privilege.Luid).is_ok() {
                let wanted = TOKEN_PRIVILEGES { PrivilegeCount: 1, Privileges: [privilege] };
                let _ = AdjustTokenPrivileges(token.0, false, Some(&wanted), 0, None, None);
            }
        }
    }
}

/// `Ok(false)` when the user declines the UAC prompt.
pub(crate) fn run_as_admin(program: &Path, arguments: &str) -> windows::core::Result<bool> {
    let (program, arguments) = (wide(program), wide(arguments));
    let mut info = SHELLEXECUTEINFOW {
        cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_FLAG_NO_UI,
        lpVerb: w!("runas"),
        lpFile: PCWSTR(program.as_ptr()),
        lpParameters: PCWSTR(arguments.as_ptr()),
        nShow: SW_SHOWNORMAL.0,
        ..Default::default()
    };
    // SAFETY: every string in `info` is NUL-terminated and outlives the call.
    match unsafe { ShellExecuteExW(&mut info) } {
        Ok(()) => Ok(true),
        Err(error) if error.code() == HRESULT::from(ERROR_CANCELLED) => Ok(false),
        Err(error) => Err(error),
    }
}

/// `(bytes, items)` in the Recycle Bin of `drive`.
pub(crate) fn recycle_bin(drive: &Path) -> windows::core::Result<(u64, u64)> {
    let drive = wide(drive);
    let mut info =
        SHQUERYRBINFO { cbSize: size_of::<SHQUERYRBINFO>() as u32, ..Default::default() };
    // SAFETY: `drive` is NUL-terminated and `info.cbSize` is set.
    unsafe { SHQueryRecycleBinW(PCWSTR(drive.as_ptr()), &mut info)? };
    let positive = |value: i64| u64::try_from(value).unwrap_or(0);
    Ok((positive(info.i64Size), positive(info.i64NumItems)))
}

pub(crate) fn empty_recycle_bin(drive: &Path) -> windows::core::Result<()> {
    let drive = wide(drive);
    let silent = SHERB_NOCONFIRMATION | SHERB_NOPROGRESSUI | SHERB_NOSOUND;
    // SAFETY: `drive` is NUL-terminated and outlives the call.
    unsafe { SHEmptyRecycleBinW(None, PCWSTR(drive.as_ptr()), silent) }
}

pub(crate) fn image_path(pid: u32) -> Option<PathBuf> {
    let mut buffer = vec![0u16; PATH_CAPACITY];
    let mut length = buffer.len() as u32;
    // SAFETY: `length` is the capacity of `buffer`; the wrapper owns the handle.
    unsafe {
        let process = OwnedHandle(OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?);
        let name = PWSTR(buffer.as_mut_ptr());
        QueryFullProcessImageNameW(process.0, PROCESS_NAME_WIN32, name, &mut length).ok()?;
    }
    Some(PathBuf::from(until_nul(&buffer)))
}

pub(crate) struct PageFile {
    pub path: String,
    pub bytes: u64,
    pub peak: u64,
}

pub(crate) fn page_files() -> Vec<PageFile> {
    const PAGE: u64 = 4096;

    unsafe extern "system" fn collect(
        context: *mut core::ffi::c_void,
        info: *mut ENUM_PAGE_FILE_INFORMATION,
        name: PCWSTR,
    ) -> BOOL {
        // SAFETY: `context` is the Vec passed below; the system keeps `info`
        // and `name` valid during the callback.
        unsafe {
            let files = &mut *context.cast::<Vec<PageFile>>();
            files.push(PageFile {
                path: name.to_string().unwrap_or_default(),
                bytes: (*info).TotalSize as u64 * PAGE,
                peak: (*info).PeakUsage as u64 * PAGE,
            });
        }
        true.into()
    }

    let mut files: Vec<PageFile> = Vec::new();
    // SAFETY: the callback runs synchronously and only touches `files`.
    let _ = unsafe { EnumPageFilesW(Some(collect), (&raw mut files).cast()) };
    files
}
