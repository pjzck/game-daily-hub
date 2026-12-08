use crate::storage::Database;
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
};
use tauri::{State, WebviewWindow};

pub(crate) mod storage;

#[derive(Clone, Copy, Ord, PartialOrd, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Tool {
    Maa,
    M9a,
    Genshin,
    Starrail,
    Mumu,
}

impl Tool {
    fn executable(self) -> &'static str {
        match self {
            Tool::Maa => "MAA.exe",
            Tool::M9a => "M9A.exe",
            Tool::Genshin => "YuanShen.exe",
            Tool::Starrail => "StarRail.exe",
            Tool::Mumu => "MuMuManager.exe",
        }
    }

    fn path_variable(self) -> &'static str {
        match self {
            Tool::Maa => "GAME_DAILY_HUB_MAA_EXE",
            Tool::M9a => "GAME_DAILY_HUB_M9A_EXE",
            Tool::Genshin => "GAME_DAILY_HUB_GENSHIN_EXE",
            Tool::Starrail => "GAME_DAILY_HUB_STARRAIL_EXE",
            Tool::Mumu => "GAME_DAILY_HUB_MUMU_MANAGER",
        }
    }

    fn matches(self, path: &Path) -> bool {
        path.file_name().is_some_and(|name| {
            name.eq_ignore_ascii_case(self.executable())
                || (self == Tool::Genshin && name.eq_ignore_ascii_case("GenshinImpact.exe"))
        })
    }

    pub(crate) fn valid_path(self, path: &Path) -> bool {
        path.is_absolute() && self.matches(path) && path.is_file()
    }
}

pub struct LaunchSettings {
    database: Database,
}

impl LaunchSettings {
    pub(crate) fn new(database: Database) -> Self {
        Self { database }
    }

    async fn paths(&self) -> Result<BTreeMap<Tool, PathBuf>, String> {
        self.database
            .run(|connection| storage::paths(connection))
            .await
    }

    pub(crate) async fn path(&self, tool: Tool) -> Result<Option<PathBuf>, String> {
        self.database
            .run(move |connection| storage::path(connection, tool))
            .await
    }

    async fn set(&self, tool: Tool, path: Option<PathBuf>) -> Result<(), String> {
        if path.as_deref().is_some_and(|path| !tool.valid_path(path)) {
            let expected = if tool == Tool::Genshin {
                "YuanShen.exe 或 GenshinImpact.exe"
            } else {
                tool.executable()
            };
            return Err(format!("请选择 {expected}。"));
        }
        self.database
            .run(move |connection| storage::set(connection, tool, path.as_deref()))
            .await
    }
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn overrides_survive_reopen_and_can_be_reset_independently() {
        tauri::async_runtime::block_on(async {
            let temp = tempfile::tempdir().unwrap();
            let directory = temp.path().join("settings");
            let game = temp.path().join("YuanShen.exe");
            let manager = temp.path().join("MuMuManager.exe");
            let launcher = temp.path().join("launcher.exe");
            for path in [&game, &manager, &launcher] {
                fs::write(path, []).unwrap();
            }
            let settings = LaunchSettings::new(crate::storage::open(&directory).unwrap());
            assert!(settings.path(Tool::Genshin).await.unwrap().is_none());
            settings
                .set(Tool::Genshin, Some(game.clone()))
                .await
                .unwrap();
            assert!(settings.set(Tool::Genshin, Some(launcher)).await.is_err());
            settings
                .set(Tool::Mumu, Some(manager.clone()))
                .await
                .unwrap();
            let settings = LaunchSettings::new(crate::storage::open(&directory).unwrap());
            assert_eq!(settings.path(Tool::Genshin).await.unwrap(), Some(game));
            assert_eq!(
                settings.path(Tool::Mumu).await.unwrap(),
                Some(manager.clone())
            );
            settings.set(Tool::Genshin, None).await.unwrap();
            assert!(settings.path(Tool::Genshin).await.unwrap().is_none());
            assert_eq!(settings.path(Tool::Mumu).await.unwrap(), Some(manager));
        });
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
enum Status {
    Ready,
    Running,
    Missing,
}

#[derive(Serialize)]
pub struct ToolStatus {
    tool: Tool,
    status: Status,
    path: Option<PathBuf>,
    source: Source,
}

#[derive(Serialize)]
pub struct LauncherProcessStatus {
    tool: Tool,
    path: PathBuf,
    status: Status,
}

#[derive(Serialize)]
#[serde(rename_all = "lowercase")]
enum Source {
    Manual,
    Environment,
    Auto,
}

#[tauri::command]
pub async fn list_automation_tools(
    settings: State<'_, LaunchSettings>,
) -> Result<Vec<ToolStatus>, String> {
    #[cfg(windows)]
    {
        let paths = settings.paths().await?;
        tauri::async_runtime::spawn_blocking(move || windows_launcher::list(&paths))
            .await
            .map_err(|_| "无法读取本机辅助工具。".into())
    }
    #[cfg(not(windows))]
    {
        let _ = settings;
        Err("当前本机启动功能支持 Windows。".into())
    }
}

#[tauri::command]
pub async fn check_launcher_processes(
    paths: BTreeMap<Tool, PathBuf>,
) -> Result<Vec<LauncherProcessStatus>, String> {
    #[cfg(windows)]
    {
        tauri::async_runtime::spawn_blocking(move || windows_launcher::process_statuses(paths))
            .await
            .map_err(|_| "无法读取本机程序进程。")?
    }
    #[cfg(not(windows))]
    {
        let _ = paths;
        Err("本机程序进程检测支持 Windows。".into())
    }
}

#[tauri::command]
pub async fn launch_automation_tool(
    tool: Tool,
    settings: State<'_, LaunchSettings>,
) -> Result<ToolStatus, String> {
    #[cfg(windows)]
    {
        let path = settings.path(tool).await?;
        tauri::async_runtime::spawn_blocking(move || windows_launcher::launch(tool, path))
            .await
            .map_err(|_| "无法启动辅助工具。")?
    }
    #[cfg(not(windows))]
    {
        let _ = (tool, settings);
        Err("当前本机启动功能支持 Windows。".into())
    }
}

#[tauri::command]
pub async fn choose_launch_path(
    tool: Tool,
    window: WebviewWindow,
    settings: State<'_, LaunchSettings>,
) -> Result<Option<ToolStatus>, String> {
    #[cfg(windows)]
    {
        let owner = window.hwnd().map_err(|_| "无法打开文件选择窗口。")?.0 as isize;
        let path =
            tauri::async_runtime::spawn_blocking(move || windows_launcher::pick(tool, owner))
                .await
                .map_err(|_| "文件选择已中断。")??;
        let Some(path) = path else { return Ok(None) };
        settings.set(tool, Some(path.clone())).await?;
        refresh_tool(tool, Some(path)).await.map(Some)
    }
    #[cfg(not(windows))]
    {
        let _ = (tool, window, settings);
        Err("当前本机启动功能支持 Windows。".into())
    }
}

#[tauri::command]
pub async fn reset_launch_path(
    tool: Tool,
    settings: State<'_, LaunchSettings>,
) -> Result<ToolStatus, String> {
    #[cfg(windows)]
    {
        settings.set(tool, None).await?;
        refresh_tool(tool, None).await
    }
    #[cfg(not(windows))]
    {
        let _ = (tool, settings);
        Err("当前本机启动功能支持 Windows。".into())
    }
}

#[cfg(windows)]
async fn refresh_tool(tool: Tool, path: Option<PathBuf>) -> Result<ToolStatus, String> {
    tauri::async_runtime::spawn_blocking(move || windows_launcher::inspect(tool, path))
        .await
        .map_err(|_| "无法读取本机程序。".into())
}

#[cfg(windows)]
pub(crate) mod windows_launcher {
    use super::{LauncherProcessStatus, Source, Status, Tool, ToolStatus};
    use crate::process_monitor::{Process, matching_pids};
    use std::{
        collections::BTreeMap,
        env,
        ffi::OsString,
        fs,
        os::windows::ffi::{OsStrExt, OsStringExt},
        path::{Path, PathBuf},
        process::Command,
        sync::{Arc, Mutex},
    };
    use windows::{
        Win32::{
            Foundation::{ERROR_CANCELLED, HWND, RPC_E_CHANGED_MODE},
            System::Com::{
                CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx,
                CoTaskMemFree, CoUninitialize, IPersistFile, STGM_READ,
            },
            UI::Shell::{
                Common::COMDLG_FILTERSPEC, FOLDERID_CommonPrograms, FOLDERID_Desktop,
                FOLDERID_Programs, FOLDERID_PublicDesktop, FOS_FILEMUSTEXIST, FOS_FORCEFILESYSTEM,
                FOS_NOCHANGEDIR, FileOpenDialog, IFileOpenDialog, IShellLinkW, KF_FLAG_DEFAULT,
                SEE_MASK_NOASYNC, SHELLEXECUTEINFOW, SHGetKnownFolderPath, SIGDN_FILESYSPATH,
                ShellExecuteExW, ShellLink,
            },
        },
        core::{GUID, Interface, PCWSTR, w},
    };

    const TOOLS: [Tool; 5] = [
        Tool::Maa,
        Tool::M9a,
        Tool::Genshin,
        Tool::Starrail,
        Tool::Mumu,
    ];
    static LAUNCHING: Mutex<()> = Mutex::new(());
    static PICKING: Mutex<()> = Mutex::new(());
    static LAUNCHER_PROCESSES: Mutex<BTreeMap<Tool, LauncherProcess>> = Mutex::new(BTreeMap::new());

    struct LauncherProcess {
        path: PathBuf,
        process: Arc<Process>,
    }

    pub(crate) struct PcGameInstallation {
        pub executable: PathBuf,
        pub edition: Option<&'static str>,
        pub launcher: Option<PathBuf>,
    }

    struct HoYoPlayInstallation {
        executable: PathBuf,
        edition: &'static str,
        launcher: Option<PathBuf>,
    }

    pub(super) fn list(paths: &BTreeMap<Tool, PathBuf>) -> Vec<ToolStatus> {
        let mut rows: Vec<_> = TOOLS
            .into_iter()
            .map(|tool| status(tool, paths.get(&tool).cloned()))
            .collect();
        detect_processes(&mut rows);
        rows
    }

    pub(super) fn inspect(tool: Tool, path: Option<PathBuf>) -> ToolStatus {
        let mut row = status(tool, path);
        detect_processes(std::slice::from_mut(&mut row));
        row
    }

    fn status(tool: Tool, manual: Option<PathBuf>) -> ToolStatus {
        let (path, source) = find_executable(tool, manual);
        let status = if path.as_deref().is_some_and(|path| tool.valid_path(path)) {
            Status::Ready
        } else {
            Status::Missing
        };
        ToolStatus {
            tool,
            status,
            path,
            source,
        }
    }

    fn detect_processes(rows: &mut [ToolStatus]) {
        let paths = rows
            .iter()
            .filter_map(|row| Some((row.tool, row.path.clone()?)))
            .collect();
        if let Ok(processes) = process_statuses(paths) {
            for process in processes {
                if let Some(row) = rows.iter_mut().find(|row| row.tool == process.tool) {
                    row.status = process.status;
                }
            }
        }
    }

    pub(super) fn launch(tool: Tool, manual: Option<PathBuf>) -> Result<ToolStatus, String> {
        if tool == Tool::Mumu {
            return Err("请在 MuMu 实例列表中选择要启动的实例。".into());
        }
        let (path, source) = find_executable(tool, manual);
        let path = path.filter(|path| tool.valid_path(path)).ok_or_else(|| {
            format!(
                "未找到 {}，请手动选择可执行文件或重新检测。",
                tool.executable()
            )
        })?;
        let _guard = LAUNCHING.lock().unwrap_or_else(|error| error.into_inner());
        let running = process_statuses(BTreeMap::from([(tool, path.clone())]))?
            .iter()
            .any(|row| row.status == Status::Running);
        if !running {
            if matches!(tool, Tool::Genshin | Tool::Starrail) {
                open_executable(&path, "游戏")?;
            } else {
                let directory = path.parent().ok_or("安装目录无效。")?;
                let child = Command::new(&path)
                    .current_dir(directory)
                    .spawn()
                    .map_err(|error| format!("无法打开 {}（{}）。", tool.executable(), error))?;
                LAUNCHER_PROCESSES
                    .lock()
                    .map_err(|_| "无法读取本机程序进程。")?
                    .insert(
                        tool,
                        LauncherProcess {
                            path: path.clone(),
                            process: Process::from(child).watch(),
                        },
                    );
            }
        }
        Ok(ToolStatus {
            tool,
            status: Status::Running,
            path: Some(path),
            source,
        })
    }

    fn find_executable(tool: Tool, manual: Option<PathBuf>) -> (Option<PathBuf>, Source) {
        if manual.is_some() {
            return (manual, Source::Manual);
        }
        if let Some(path) = env::var_os(tool.path_variable()).map(PathBuf::from) {
            return (Some(path), Source::Environment);
        }
        let detected = match tool {
            Tool::Mumu => crate::mumu::managers().into_iter().next(),
            Tool::Genshin | Tool::Starrail => hoyoplay_installation(tool, None)
                .map(|install| install.executable)
                .or_else(|| find_shortcut(tool)),
            _ => find_shortcut(tool),
        };
        (detected, Source::Auto)
    }

    fn find_shortcut(tool: Tool) -> Option<PathBuf> {
        search_shortcuts(|path| {
            if tool.valid_path(&path) {
                return Some(path);
            }
            legacy_launcher_game(tool, &path)
        })
    }

    fn search_shortcuts(resolve: impl Fn(PathBuf) -> Option<PathBuf>) -> Option<PathBuf> {
        let _com = ComApartment::initialize()?;
        [
            (&FOLDERID_Desktop, 0),
            (&FOLDERID_PublicDesktop, 0),
            (&FOLDERID_Programs, 4),
            (&FOLDERID_CommonPrograms, 4),
        ]
        .into_iter()
        .find_map(|(folder, depth)| find_shortcut_target(&known_folder(folder)?, depth, &resolve))
    }

    pub(crate) fn ini_value(path: &Path, key: &str) -> Option<String> {
        let config = fs::read_to_string(path).ok()?;
        config
            .trim_start_matches('\u{feff}')
            .lines()
            .filter_map(|line| line.split_once('='))
            .find(|(name, _)| name.trim().eq_ignore_ascii_case(key))
            .map(|(_, value)| value.trim().trim_matches('"').trim().to_owned())
            .filter(|value| !value.is_empty())
    }

    fn legacy_launcher_game(tool: Tool, launcher: &Path) -> Option<PathBuf> {
        if !matches!(tool, Tool::Genshin | Tool::Starrail)
            || !launcher
                .file_name()
                .is_some_and(|name| name.eq_ignore_ascii_case("launcher.exe"))
        {
            return None;
        }
        let config = launcher.parent()?.join("config.ini");
        let directory = ini_value(&config, "game_install_path")?;
        game_in_directory(tool, Path::new(&directory))
    }

    pub(crate) fn pc_game_installation(
        tool: Tool,
        manual: Option<PathBuf>,
    ) -> Result<PcGameInstallation, String> {
        if !matches!(tool, Tool::Genshin | Tool::Starrail) {
            return Err("这个入口没有 PC 游戏版本。".into());
        }
        let (path, _) = find_executable(tool, manual);
        let executable = path
            .filter(|path| tool.valid_path(path))
            .ok_or("未找到有效的游戏安装。")?;
        let registered = hoyoplay_installation(tool, Some(&executable));
        let edition = registered.as_ref().map(|install| install.edition);
        let launcher = registered.and_then(|install| install.launcher).or_else(|| {
            let matching_launcher = |path: PathBuf| {
                if !path.is_absolute() || !path.is_file() {
                    return None;
                }
                legacy_launcher_game(tool, &path)
                    .filter(|game| same_path(game, &executable))
                    .map(|_| path)
            };
            let directory = executable.parent()?;
            directory
                .ancestors()
                .take(2)
                .find_map(|directory| matching_launcher(directory.join("launcher.exe")))
                .or_else(|| search_shortcuts(matching_launcher))
        });
        Ok(PcGameInstallation {
            executable,
            edition,
            launcher,
        })
    }

    fn game_in_directory(tool: Tool, directory: &Path) -> Option<PathBuf> {
        let path = directory.join(tool.executable());
        if tool.valid_path(&path) {
            return Some(path);
        }
        (tool == Tool::Genshin)
            .then(|| directory.join("GenshinImpact.exe"))
            .filter(|path| tool.valid_path(path))
    }

    fn hoyoplay_installation(tool: Tool, matching: Option<&Path>) -> Option<HoYoPlayInstallation> {
        use winreg::{RegKey, enums::HKEY_CURRENT_USER};
        let editions = match tool {
            Tool::Genshin => ["hk4e_cn", "hk4e_global"],
            Tool::Starrail => ["hkrpg_cn", "hkrpg_global"],
            _ => return None,
        };
        let user = RegKey::predef(HKEY_CURRENT_USER);
        for edition in editions {
            for root in [r"Software\miHoYo\HYP", r"Software\Cognosphere\HYP"] {
                let Ok(launcher) = user.open_subkey(root) else {
                    continue;
                };
                for channel in launcher.enum_keys().flatten() {
                    let Ok(channel) = launcher.open_subkey(channel) else {
                        continue;
                    };
                    let Ok(game) = channel.open_subkey(edition) else {
                        continue;
                    };
                    let Ok(directory) = game.get_value::<String, _>("GameInstallPath") else {
                        continue;
                    };
                    if let Some(executable) = game_in_directory(tool, Path::new(&directory))
                        && matching.is_none_or(|path| same_path(path, &executable))
                    {
                        let launcher = channel
                            .get_value::<String, _>("InstallPath")
                            .ok()
                            .map(|directory| Path::new(&directory).join("launcher.exe"))
                            .filter(|path| path.is_absolute() && path.is_file());
                        return Some(HoYoPlayInstallation {
                            executable,
                            edition,
                            launcher,
                        });
                    }
                }
            }
        }
        None
    }

    fn wide(path: &Path) -> Vec<u16> {
        path.as_os_str().encode_wide().chain([0]).collect()
    }

    pub(crate) fn open_executable(path: &Path, name: &str) -> Result<(), String> {
        let _com = ComApartment::initialize().ok_or("无法初始化 Windows 启动服务。")?;
        let executable = wide(path);
        let directory = wide(path.parent().ok_or("安装目录无效。")?);
        let mut info = SHELLEXECUTEINFOW {
            cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
            fMask: SEE_MASK_NOASYNC,
            lpVerb: w!("open"),
            lpFile: PCWSTR(executable.as_ptr()),
            lpDirectory: PCWSTR(directory.as_ptr()),
            nShow: 1, // SW_SHOWNORMAL
            ..Default::default()
        };
        unsafe { ShellExecuteExW(&mut info) }.map_err(|error| {
            if error.code() == ERROR_CANCELLED.to_hresult() {
                format!("已取消启动{name}。")
            } else {
                format!("无法打开{name}（{}）。", error.code())
            }
        })
    }

    pub(super) fn pick(tool: Tool, owner: isize) -> Result<Option<PathBuf>, String> {
        let _picking = PICKING.try_lock().map_err(|_| "已有文件选择窗口打开。")?;
        let _com = ComApartment::initialize().ok_or("无法打开文件选择窗口。")?;
        let mask = if tool == Tool::Genshin {
            w!("YuanShen.exe;GenshinImpact.exe")
        } else {
            w!("*.exe")
        };
        let title = format!("选择 {}", tool.executable());
        let title: Vec<u16> = title.encode_utf16().chain([0]).collect();
        let pick = || unsafe {
            let dialog: IFileOpenDialog =
                CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER)?;
            dialog.SetTitle(PCWSTR(title.as_ptr()))?;
            dialog.SetOptions(
                dialog.GetOptions()? | FOS_FORCEFILESYSTEM | FOS_FILEMUSTEXIST | FOS_NOCHANGEDIR,
            )?;
            dialog.SetFileTypes(&[COMDLG_FILTERSPEC {
                pszName: w!("可执行文件"),
                pszSpec: mask,
            }])?;
            dialog.Show(Some(HWND(owner as *mut _)))?;
            let selected = dialog.GetResult()?.GetDisplayName(SIGDN_FILESYSPATH)?;
            let path = PathBuf::from(OsString::from_wide(selected.as_wide()));
            CoTaskMemFree(Some(selected.0.cast()));
            Ok::<_, windows::core::Error>(path)
        };
        match pick() {
            Ok(path) => Ok(Some(path)),
            Err(error) if error.code() == ERROR_CANCELLED.to_hresult() => Ok(None),
            Err(_) => Err("无法打开或读取文件选择窗口。".into()),
        }
    }

    // Shell links can be read on an existing COM apartment too. Balance only
    // the initializations that succeed on this thread.
    struct ComApartment(bool);

    impl ComApartment {
        fn initialize() -> Option<Self> {
            let status = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
            (status.is_ok() || status == RPC_E_CHANGED_MODE).then_some(Self(status.is_ok()))
        }
    }

    impl Drop for ComApartment {
        fn drop(&mut self) {
            if self.0 {
                unsafe { CoUninitialize() };
            }
        }
    }

    fn known_folder(folder: &GUID) -> Option<PathBuf> {
        unsafe {
            let path = SHGetKnownFolderPath(folder, KF_FLAG_DEFAULT, None).ok()?;
            let directory = PathBuf::from(OsString::from_wide(path.as_wide()));
            CoTaskMemFree(Some(path.0.cast()));
            Some(directory)
        }
    }

    fn find_shortcut_target(
        directory: &Path,
        depth: usize,
        resolve: &impl Fn(PathBuf) -> Option<PathBuf>,
    ) -> Option<PathBuf> {
        for entry in fs::read_dir(directory).ok()?.flatten() {
            let path = entry.path();
            if depth > 0 && entry.file_type().is_ok_and(|kind| kind.is_dir()) {
                if let Some(target) = find_shortcut_target(&path, depth - 1, resolve) {
                    return Some(target);
                }
            } else if path
                .extension()
                .is_some_and(|extension| extension.eq_ignore_ascii_case("lnk"))
                && let Some(target) = shortcut_target(&path).and_then(resolve)
            {
                return Some(target);
            }
        }
        None
    }

    fn shortcut_target(path: &Path) -> Option<PathBuf> {
        let filename = wide(path);
        let mut target = vec![0; 32_768];
        unsafe {
            let link: IShellLinkW =
                CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER).ok()?;
            link.cast::<IPersistFile>()
                .ok()?
                .Load(PCWSTR(filename.as_ptr()), STGM_READ)
                .ok()?;
            link.GetPath(&mut target, std::ptr::null_mut(), 0).ok()?;
        }
        Some(path_from_buffer(&target))
    }

    fn path_from_buffer(buffer: &[u16]) -> PathBuf {
        let end = buffer
            .iter()
            .position(|&value| value == 0)
            .unwrap_or(buffer.len());
        PathBuf::from(OsString::from_wide(&buffer[..end]))
    }

    pub(super) fn process_statuses(
        paths: BTreeMap<Tool, PathBuf>,
    ) -> Result<Vec<LauncherProcessStatus>, String> {
        let mut rows: Vec<_> = paths
            .into_iter()
            .filter(|(tool, _)| *tool != Tool::Mumu)
            .map(|(tool, path)| LauncherProcessStatus {
                status: if tool.valid_path(&path) {
                    Status::Ready
                } else {
                    Status::Missing
                },
                tool,
                path,
            })
            .collect();
        let mut tracked = LAUNCHER_PROCESSES
            .lock()
            .map_err(|_| "无法读取本机程序进程。")?;
        tracked.retain(|tool, process| {
            rows.iter()
                .find(|row| row.tool == *tool)
                .is_none_or(|row| row.status == Status::Ready && row.path == process.path)
                && process.process.is_running() == Some(true)
        });
        for row in &mut rows {
            if tracked.contains_key(&row.tool) {
                row.status = Status::Running;
            }
        }

        let undiscovered: Vec<_> = rows
            .iter()
            .filter(|row| row.status == Status::Ready)
            .map(|row| row.tool)
            .collect();
        if undiscovered.is_empty() {
            return Ok(rows);
        }
        for pid in process_ids(&undiscovered).map_err(|_| "无法读取 Windows 进程列表。")? {
            let Some(process) = Process::open(pid) else {
                continue;
            };
            let Some(path) = process.image_path() else {
                continue;
            };
            let Some(row) = rows
                .iter_mut()
                .find(|row| row.status == Status::Ready && same_path(&row.path, &path))
            else {
                continue;
            };
            let running = process.is_running();
            if running == Some(false) {
                continue;
            }
            if running == Some(true) {
                tracked.insert(
                    row.tool,
                    LauncherProcess {
                        path: row.path.clone(),
                        process: process.watch(),
                    },
                );
            }
            row.status = Status::Running;
        }
        Ok(rows)
    }

    fn process_ids(tools: &[Tool]) -> windows::core::Result<Vec<u32>> {
        matching_pids(|name| {
            tools
                .iter()
                .any(|tool| *tool != Tool::Mumu && tool.matches(Path::new(name)))
        })
    }

    fn same_path(left: &Path, right: &Path) -> bool {
        let left = fs::canonicalize(left).unwrap_or_else(|_| left.to_owned());
        let right = fs::canonicalize(right).unwrap_or_else(|_| right.to_owned());
        left.as_os_str().eq_ignore_ascii_case(right.as_os_str())
    }

    #[cfg(test)]
    mod tests {
        use super::*;
        use std::{os::windows::process::CommandExt, process::Stdio};
        use windows::Win32::System::Threading::CREATE_NO_WINDOW;

        #[test]
        fn detects_each_launcher_exiting_independently() {
            let directory = tempfile::tempdir().unwrap();
            let cmd = PathBuf::from(env::var_os("SystemRoot").unwrap()).join(r"System32\cmd.exe");
            let mut paths = BTreeMap::new();
            let start = |tool: Tool, paths: &mut BTreeMap<_, _>| {
                let path = directory.path().join(tool.executable());
                fs::copy(&cmd, &path).unwrap();
                let child = Command::new(&path)
                    .args(["/d", "/q", "/c", "set", "/p", "input="])
                    .stdin(Stdio::piped())
                    .stdout(Stdio::null())
                    .stderr(Stdio::null())
                    .creation_flags(CREATE_NO_WINDOW.0)
                    .spawn()
                    .unwrap();
                paths.insert(tool, path);
                child
            };
            let children = [Tool::Maa, Tool::M9a, Tool::Genshin, Tool::Starrail]
                .map(|tool| (tool, start(tool, &mut paths)));
            let mut expected: BTreeMap<_, _> =
                paths.keys().map(|tool| (*tool, Status::Running)).collect();
            let check = |expected: &BTreeMap<Tool, Status>| {
                let rows = process_statuses(paths.clone()).unwrap();
                assert_eq!(rows.len(), expected.len());
                for row in rows {
                    assert!(
                        row.status == expected[&row.tool],
                        "{}",
                        row.tool.executable()
                    );
                }
            };
            check(&expected);
            {
                let tracked = LAUNCHER_PROCESSES.lock().unwrap();
                assert!(paths.keys().all(|tool| tracked.contains_key(tool)));
            }

            for (tool, mut child) in children {
                // Child::wait closes the piped stdin so the placeholder exits.
                child.wait().unwrap();
                expected.insert(tool, Status::Ready);
                check(&expected);
                assert!(!LAUNCHER_PROCESSES.lock().unwrap().contains_key(&tool));
            }
        }
    }
}
