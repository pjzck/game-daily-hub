use std::{
    ffi::{OsStr, OsString},
    os::windows::{
        ffi::OsStringExt,
        io::{AsRawHandle, FromRawHandle, OwnedHandle},
    },
    path::PathBuf,
    process::Child,
    sync::{
        Arc, Mutex, Weak,
        atomic::{AtomicBool, Ordering},
    },
};
use windows::{
    Win32::{
        Foundation::{ERROR_NO_MORE_FILES, HANDLE, STILL_ACTIVE, WAIT_OBJECT_0, WAIT_TIMEOUT},
        System::{
            Diagnostics::ToolHelp::{
                CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW,
                TH32CS_SNAPPROCESS,
            },
            Threading::{
                GetExitCodeProcess, OpenProcess, PROCESS_ACCESS_RIGHTS, PROCESS_NAME_FORMAT,
                PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SYNCHRONIZE, QueryFullProcessImageNameW,
                WaitForSingleObject,
            },
        },
    },
    core::PWSTR,
};

// The adapters own their process handles. Removed targets can drop without waiting for a scan.
static WATCHED: Mutex<Vec<Weak<Process>>> = Mutex::new(Vec::new());

pub(crate) struct Process {
    handle: OwnedHandle,
    exited: AtomicBool,
}

impl From<Child> for Process {
    fn from(child: Child) -> Self {
        Self {
            handle: child.into(),
            exited: AtomicBool::new(false),
        }
    }
}

impl Process {
    pub(crate) fn open(pid: u32) -> Option<Self> {
        let open = |access: PROCESS_ACCESS_RIGHTS| {
            let HANDLE(raw) = unsafe { OpenProcess(access, false, pid) }.ok()?;
            Some(Self {
                handle: unsafe { OwnedHandle::from_raw_handle(raw) },
                exited: AtomicBool::new(false),
            })
        };
        open(PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SYNCHRONIZE)
            .or_else(|| open(PROCESS_QUERY_LIMITED_INFORMATION))
    }

    pub(crate) fn watch(self) -> Arc<Self> {
        let process = Arc::new(self);
        WATCHED
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .push(Arc::downgrade(&process));
        process
    }

    pub(crate) fn is_running(&self) -> Option<bool> {
        if self.exited.load(Ordering::Relaxed) {
            return Some(false);
        }
        let handle = HANDLE(self.handle.as_raw_handle());
        let running = match unsafe { WaitForSingleObject(handle, 0) } {
            WAIT_TIMEOUT => Some(true),
            WAIT_OBJECT_0 => Some(false),
            _ => {
                let mut code = 0;
                unsafe { GetExitCodeProcess(handle, &mut code) }.ok()?;
                // A process can also exit with STILL_ACTIVE, so that value is inconclusive.
                (code != STILL_ACTIVE.0 as u32).then_some(false)
            }
        };
        if running == Some(false) {
            self.exited.store(true, Ordering::Relaxed);
        }
        running
    }

    pub(crate) fn image_path(&self) -> Option<PathBuf> {
        let mut buffer = vec![0; 32_768];
        let mut len = buffer.len() as u32;
        unsafe {
            QueryFullProcessImageNameW(
                HANDLE(self.handle.as_raw_handle()),
                PROCESS_NAME_FORMAT(0),
                PWSTR(buffer.as_mut_ptr()),
                &mut len,
            )
        }
        .ok()?;
        Some(PathBuf::from(OsString::from_wide(&buffer[..len as usize])))
    }
}

pub(crate) fn observe_exits() {
    WATCHED
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .retain(|process| {
            process
                .upgrade()
                .is_some_and(|process| process.is_running() != Some(false))
        });
}

pub(crate) fn matching_pids(matches: impl Fn(&OsStr) -> bool) -> windows::core::Result<Vec<u32>> {
    let snapshot = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) }?;
    let _handle = unsafe { OwnedHandle::from_raw_handle(snapshot.0) };
    let mut entry = PROCESSENTRY32W {
        dwSize: size_of::<PROCESSENTRY32W>() as u32,
        ..Default::default()
    };
    unsafe { Process32FirstW(snapshot, &mut entry) }?;
    let mut pids = Vec::new();
    loop {
        let end = entry
            .szExeFile
            .iter()
            .position(|&c| c == 0)
            .unwrap_or(entry.szExeFile.len());
        let name = OsString::from_wide(&entry.szExeFile[..end]);
        if matches(&name) {
            pids.push(entry.th32ProcessID);
        }
        if let Err(error) = unsafe { Process32NextW(snapshot, &mut entry) } {
            if error.code() == ERROR_NO_MORE_FILES.to_hresult() {
                return Ok(pids);
            }
            return Err(error);
        }
    }
}
