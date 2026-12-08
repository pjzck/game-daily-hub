use crate::automation_tools::{LaunchSettings, Tool};
#[cfg(windows)]
use crate::process_monitor::Process;
use serde::Serialize;
use serde_json::Value;
#[cfg(windows)]
use std::{
    collections::{HashMap, HashSet},
    fs,
    path::{Path, PathBuf},
    process::Output,
    sync::{Arc, LazyLock, Mutex},
    time::Duration,
};
use tauri::State;
#[cfg(windows)]
use tauri::{AppHandle, Manager};

#[cfg(windows)]
static STARTING_INSTANCES: LazyLock<Mutex<HashSet<u32>>> = LazyLock::new(Mutex::default);

#[cfg(windows)]
struct StartingInstance<'a> {
    instances: &'a Mutex<HashSet<u32>>,
    index: u32,
}

#[cfg(windows)]
impl<'a> StartingInstance<'a> {
    fn acquire(instances: &'a Mutex<HashSet<u32>>, index: u32) -> Result<Self, String> {
        if !instances
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .insert(index)
        {
            return Err("该 MuMu 实例正在启动。".into());
        }
        Ok(Self { instances, index })
    }
}

#[cfg(windows)]
impl Drop for StartingInstance<'_> {
    fn drop(&mut self) {
        self.instances
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .remove(&self.index);
    }
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Instance {
    index: u32,
    name: String,
    android_version: Option<String>,
    status: &'static str,
    adb: Option<String>,
    can_start: bool,
    #[serde(skip)]
    player_pid: Option<u32>,
    #[serde(skip)]
    headless_pid: Option<u32>,
}

#[cfg(windows)]
#[derive(Default)]
pub(crate) struct InstanceMonitor {
    snapshot: Mutex<Option<Installation>>,
    query_lock: tokio::sync::Mutex<()>,
}

#[cfg(windows)]
struct Installation {
    selection: Option<PathBuf>,
    manager: PathBuf,
    instances: Vec<MonitoredInstance>,
}

#[cfg(windows)]
struct MonitoredInstance {
    row: Instance,
    process: Option<(u32, Arc<Process>)>,
}

#[cfg(windows)]
impl InstanceMonitor {
    fn snapshot(&self) -> std::sync::MutexGuard<'_, Option<Installation>> {
        self.snapshot
            .lock()
            .unwrap_or_else(|error| error.into_inner())
    }

    async fn refresh(&self, settings: &LaunchSettings) -> Result<(PathBuf, Vec<Instance>), String> {
        let _query = self.query_lock.lock().await;
        let selection = settings.path(Tool::Mumu).await?;
        {
            let mut snapshot = self.snapshot();
            if snapshot
                .as_ref()
                .is_some_and(|current| current.selection != selection)
            {
                *snapshot = None;
            }
        }
        let (manager, rows) = resolve_installation(selection.clone()).await?;
        let rows = self.record(selection, &manager, rows);
        Ok((manager, rows))
    }

    async fn refresh_manager(&self, manager: &Path) -> Result<Vec<Instance>, String> {
        let _query = self.query_lock.lock().await;
        let rows = query(manager).await?;
        let selection = self
            .snapshot()
            .as_ref()
            .filter(|current| current.manager == manager)
            .map(|current| current.selection.clone());
        if let Some(selection) = selection {
            Ok(self.record(selection, manager, rows))
        } else {
            Ok(rows)
        }
    }

    fn record(
        &self,
        selection: Option<PathBuf>,
        manager: &Path,
        rows: Vec<Instance>,
    ) -> Vec<Instance> {
        let mut pids = HashMap::new();
        for row in &rows {
            for pid in row.pids() {
                *pids.entry(pid).or_insert(0) += 1;
            }
        }
        let directory = manager.parent().unwrap_or(manager);
        let root = match directory.file_name().and_then(|name| name.to_str()) {
            Some(name)
                if name.eq_ignore_ascii_case("nx_main") || name.eq_ignore_ascii_case("shell") =>
            {
                directory.parent().unwrap_or(directory)
            }
            _ => directory,
        };
        let root = fs::canonicalize(root).unwrap_or_else(|_| root.to_owned());
        let mut snapshot = self.snapshot();
        let mut previous: HashMap<_, _> = snapshot
            .take()
            .filter(|current| current.manager == manager)
            .into_iter()
            .flat_map(|current| current.instances)
            .filter_map(|instance| {
                instance
                    .process
                    .map(|process| (instance.row.index, process))
            })
            .collect();
        let instances: Vec<_> = rows
            .into_iter()
            .map(|row| {
                // The VM is per instance. A shared player process cannot identify one instance.
                let pid = row
                    .headless_pid
                    .or(row.player_pid)
                    .filter(|pid| pids[pid] == 1);
                let process = pid.and_then(|pid| {
                    if let Some((_, process)) =
                        previous.remove(&row.index).filter(|(old, _)| *old == pid)
                    {
                        return Some((pid, process));
                    }
                    let process = Process::open(pid)?;
                    let path = fs::canonicalize(process.image_path()?).ok()?;
                    path.ancestors()
                        .any(|path| path.as_os_str().eq_ignore_ascii_case(root.as_os_str()))
                        .then(|| (pid, process.watch()))
                });
                MonitoredInstance { row, process }
            })
            .collect();
        let rows = instances.iter().map(MonitoredInstance::current).collect();
        *snapshot = Some(Installation {
            selection,
            manager: manager.to_owned(),
            instances,
        });
        rows
    }

    fn current(&self) -> Option<Vec<Instance>> {
        Some(
            self.snapshot()
                .as_ref()?
                .instances
                .iter()
                .map(MonitoredInstance::current)
                .collect(),
        )
    }
}

#[cfg(windows)]
impl Instance {
    fn pids(&self) -> impl Iterator<Item = u32> {
        [
            self.headless_pid,
            self.player_pid
                .filter(|pid| Some(*pid) != self.headless_pid),
        ]
        .into_iter()
        .flatten()
    }
}

#[cfg(windows)]
impl MonitoredInstance {
    fn current(&self) -> Instance {
        let mut row = self.row.clone();
        if matches!(row.status, "running" | "starting")
            && self
                .process
                .as_ref()
                .is_some_and(|(_, process)| process.is_running() == Some(false))
        {
            row.status = "stopped";
            row.adb = None;
            // Enable launch once the manager confirms that it finished shutting down.
            row.can_start = false;
        }
        row
    }
}

#[cfg(windows)]
pub(crate) fn monitor_instances(app: AppHandle) {
    tauri::async_runtime::spawn(async move {
        let monitor = app.state::<InstanceMonitor>();
        loop {
            tokio::time::sleep(Duration::from_secs(5)).await;
            let manager = monitor
                .snapshot()
                .as_ref()
                .map(|current| current.manager.clone());
            if let Some(manager) = manager {
                let _ = monitor.refresh_manager(&manager).await;
            }
        }
    });
}

#[tauri::command]
pub async fn list_mumu_instances(
    settings: State<'_, LaunchSettings>,
    app: tauri::AppHandle,
) -> Result<Vec<Instance>, String> {
    #[cfg(windows)]
    {
        app.state::<InstanceMonitor>()
            .refresh(&settings)
            .await
            .map(|(_, instances)| instances)
    }
    #[cfg(not(windows))]
    {
        let _ = (settings, app);
        Err("当前 MuMu 查询支持 Windows。".into())
    }
}

#[tauri::command]
pub fn check_mumu_instance_processes(app: tauri::AppHandle) -> Option<Vec<Instance>> {
    #[cfg(windows)]
    {
        app.state::<InstanceMonitor>().current()
    }
    #[cfg(not(windows))]
    {
        let _ = app;
        None
    }
}

#[tauri::command]
pub async fn start_mumu_instance(
    index: u32,
    name: String,
    settings: State<'_, LaunchSettings>,
    app: tauri::AppHandle,
) -> Result<Instance, String> {
    #[cfg(windows)]
    {
        let _start = StartingInstance::acquire(&STARTING_INSTANCES, index)?;
        let monitor = app.state::<InstanceMonitor>();
        let (manager, instances) = monitor.refresh(&settings).await?;
        let instance = find_instance(instances, index)?;
        if instance.name != name {
            return Err("MuMu 实例已变化，请刷新列表后重试。".into());
        }
        match instance.status {
            "running" => return Ok(instance),
            "starting" => {}
            _ if instance.can_start => launch(&manager, index).await?,
            _ => return Err("无法确认该实例已停止，请在 MuMu 中检查后刷新。".into()),
        }

        tokio::time::timeout(
            Duration::from_secs(60),
            wait_for_android(&monitor, &manager, index),
        )
        .await
        .map_err(|_| "MuMu 未在 60 秒内完成启动，请刷新实例查看最新状态。")?
    }
    #[cfg(not(windows))]
    {
        let _ = (index, name, settings, app);
        Err("当前 MuMu 启动支持 Windows。".into())
    }
}

#[cfg(windows)]
async fn resolve_installation(manual: Option<PathBuf>) -> Result<(PathBuf, Vec<Instance>), String> {
    if let Some(manager) = manual {
        if !Tool::Mumu.valid_path(&manager) {
            return Err("手动指定的 MuMu 管理程序已不可用，请重新选择或恢复自动检测。".into());
        }
        let instances = query(&manager).await?;
        return Ok((manager, instances));
    }
    let mut error =
        "未找到 MuMu 安装。可用 GAME_DAILY_HUB_MUMU_MANAGER 指定 MuMuManager.exe。".into();
    for manager in managers() {
        match query(&manager).await {
            Ok(instances) => return Ok((manager, instances)),
            Err(reason) => error = reason,
        }
    }
    Err(error)
}

#[cfg(windows)]
fn find_instance(instances: Vec<Instance>, index: u32) -> Result<Instance, String> {
    instances
        .into_iter()
        .find(|instance| instance.index == index)
        .ok_or_else(|| "找不到该 MuMu 实例，请刷新列表。".into())
}

#[cfg(windows)]
pub(crate) fn managers() -> Vec<PathBuf> {
    use winreg::{
        RegKey,
        enums::{
            HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, KEY_READ, KEY_WOW64_32KEY, KEY_WOW64_64KEY,
        },
    };

    let mut candidates = Vec::new();
    if let Some(override_path) = std::env::var_os("GAME_DAILY_HUB_MUMU_MANAGER") {
        let path = PathBuf::from(override_path);
        if Tool::Mumu.valid_path(&path) {
            candidates.push(path);
        }
        return candidates;
    }
    let uninstall = r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall";
    for (hive, view) in [
        (HKEY_CURRENT_USER, KEY_WOW64_64KEY),
        (HKEY_LOCAL_MACHINE, KEY_WOW64_64KEY),
        (HKEY_LOCAL_MACHINE, KEY_WOW64_32KEY),
    ] {
        let Ok(root) = RegKey::predef(hive).open_subkey_with_flags(uninstall, KEY_READ | view)
        else {
            continue;
        };
        for key in root.enum_keys().flatten() {
            let Ok(entry) = root.open_subkey_with_flags(key, KEY_READ | view) else {
                continue;
            };
            let name: String = entry.get_value("DisplayName").unwrap_or_default();
            if !name.to_ascii_lowercase().contains("mumu") {
                continue;
            }
            let location: String = entry.get_value("InstallLocation").unwrap_or_default();
            let location =
                PathBuf::from(location.trim_matches(|c: char| c.is_whitespace() || c == '"'));
            if !location.is_absolute() {
                continue;
            }
            for directory in ["nx_main", "shell", ""] {
                let path = location.join(directory).join("MuMuManager.exe");
                if path.is_file() && !candidates.contains(&path) {
                    candidates.push(path);
                }
            }
        }
    }
    candidates
}

#[cfg(windows)]
async fn manager_output(path: &Path, args: &[&str], timeout: Duration) -> Result<Output, String> {
    use std::process::Stdio;
    const CREATE_NO_WINDOW: u32 = 0x08000000;

    let mut command = tokio::process::Command::new(path);
    command
        .args(args)
        .current_dir(path.parent().ok_or("MuMu 管理程序路径无效。")?)
        .creation_flags(CREATE_NO_WINDOW)
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .kill_on_drop(true);
    tokio::time::timeout(timeout, command.output())
        .await
        .map_err(|_| "MuMu 管理程序响应超时，请刷新实例查看状态。")?
        .map_err(|_| "无法运行 MuMu 管理程序，请检查安装和权限。".into())
}

#[cfg(windows)]
fn check_exit(output: &Output, operation: &str) -> Result<(), String> {
    if output.status.success() {
        Ok(())
    } else {
        Err(format!(
            "MuMu {operation}失败（退出码 {}）。",
            output
                .status
                .code()
                .map_or_else(|| "未知".to_string(), |code| code.to_string())
        ))
    }
}

#[cfg(windows)]
async fn query(path: &Path) -> Result<Vec<Instance>, String> {
    let output = manager_output(path, &["info", "-v", "all"], Duration::from_secs(8)).await?;
    check_exit(&output, "实例查询")?;
    parse_instances(&output.stdout)
}

#[cfg(windows)]
async fn launch(path: &Path, index: u32) -> Result<(), String> {
    let index = index.to_string();
    let output = manager_output(
        path,
        &["control", "-v", &index, "launch"],
        Duration::from_secs(15),
    )
    .await?;
    check_exit(&output, "启动")?;
    check_launch_reply(&output.stdout)
}

fn check_launch_reply(bytes: &[u8]) -> Result<(), String> {
    let bytes = bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(bytes);
    // Some releases report an application error in JSON while exiting with code zero.
    let value: Value = match serde_json::from_slice(bytes) {
        Ok(value) => value,
        Err(_) => return Ok(()),
    };
    let error = |reply: &Value| {
        ["errcode", "error_code"]
            .into_iter()
            .filter_map(|key| read_code(&reply[key]))
            .find(|&code| code != 0)
    };
    let code = error(&value).or_else(|| value.as_object()?.values().find_map(error));
    match code {
        Some(code) => Err(format!("MuMu 管理程序拒绝启动（错误码 {code}）。")),
        None => Ok(()),
    }
}

#[cfg(windows)]
async fn wait_for_android(
    monitor: &InstanceMonitor,
    path: &Path,
    index: u32,
) -> Result<Instance, String> {
    loop {
        tokio::time::sleep(Duration::from_secs(2)).await;
        let instances = monitor
            .refresh_manager(path)
            .await
            .map_err(|reason| format!("已发出启动请求。{reason}"))?;
        let instance = find_instance(instances, index)?;
        match instance.status {
            "running" => return Ok(instance),
            "error" => return Err("MuMu 实例报告启动异常，请在模拟器中检查。".into()),
            _ => {}
        }
    }
}

fn read_code(value: &Value) -> Option<i64> {
    value.as_i64().or_else(|| value.as_str()?.parse().ok())
}

fn parse_instances(bytes: &[u8]) -> Result<Vec<Instance>, String> {
    let bytes = bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(bytes);
    let value: Value =
        serde_json::from_slice(bytes).map_err(|_| "MuMu 返回的数据格式无法识别。")?;
    let rows: Vec<(Option<&str>, &Value)> = match &value {
        Value::Object(entries) => entries
            .iter()
            .map(|(key, value)| (Some(key.as_str()), value))
            .collect(),
        Value::Array(entries) => entries.iter().map(|value| (None, value)).collect(),
        _ => return Err("MuMu 返回的实例列表格式不受支持。".into()),
    };
    let has_rows = !rows.is_empty();
    let mut instances = Vec::new();
    for (key, row) in rows {
        if !row.is_object() {
            continue;
        }
        let index = row["index"]
            .as_u64()
            .and_then(|value| value.try_into().ok())
            .or_else(|| row["index"].as_str().or(key)?.parse::<u32>().ok());
        let Some(index) = index else { continue };
        let code = |key: &str| read_code(&row[key]).unwrap_or_default();
        let android_started = row["is_android_started"].as_bool();
        let process_started = row["is_process_started"].as_bool();
        let status = if code("error_code") != 0 || code("launch_err_code") != 0 {
            "error"
        } else if android_started == Some(true) {
            "running"
        } else if process_started == Some(true) {
            "starting"
        } else if process_started == Some(false) {
            "stopped"
        } else {
            "unknown"
        };
        let adb = row["adb_host_ip"]
            .as_str()
            .filter(|host| !host.is_empty())
            .zip(
                row["adb_port"]
                    .as_u64()
                    .or_else(|| row["adb_port"].as_str()?.parse().ok()),
            )
            .filter(|(_, port)| (1..=65535).contains(port))
            .map(|(host, port)| format!("{host}:{port}"));
        instances.push(Instance {
            index,
            name: row["name"]
                .as_str()
                .filter(|name| !name.is_empty())
                .map_or_else(|| format!("MuMu {index}"), str::to_owned),
            android_version: row["android_version"].as_str().map(str::to_owned),
            status,
            adb,
            can_start: process_started == Some(false) && android_started != Some(true),
            player_pid: read_pid(&row["pid"]),
            headless_pid: read_pid(&row["headless_pid"]),
        });
    }
    if has_rows && instances.is_empty() {
        return Err("MuMu 返回的列表中没有可识别的实例。".into());
    }
    instances.sort_by_key(|instance| instance.index);
    Ok(instances)
}

fn read_pid(value: &Value) -> Option<u32> {
    u32::try_from(read_code(value)?)
        .ok()
        .filter(|&pid| pid != 0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(windows)]
    #[test]
    fn different_instances_can_start_while_duplicate_requests_are_rejected() {
        let instances = Mutex::default();
        let first = StartingInstance::acquire(&instances, 0).unwrap();
        let second = StartingInstance::acquire(&instances, 1).unwrap();
        assert!(StartingInstance::acquire(&instances, 0).is_err());
        assert!(StartingInstance::acquire(&instances, 1).is_err());
        drop(first);
        assert!(StartingInstance::acquire(&instances, 0).is_ok());
        assert!(StartingInstance::acquire(&instances, 1).is_err());
        drop(second);
        assert!(StartingInstance::acquire(&instances, 1).is_ok());
    }

    #[cfg(windows)]
    #[test]
    fn reports_each_vm_exit_before_the_manager_refreshes() {
        use std::{
            env,
            os::windows::process::CommandExt,
            process::{Command, Stdio},
        };

        let installation = tempfile::tempdir().unwrap();
        let executable = installation.path().join("MuMuVMMHeadless.exe");
        let cmd = PathBuf::from(env::var_os("SystemRoot").unwrap()).join(r"System32\cmd.exe");
        fs::copy(cmd, &executable).unwrap();
        let spawn = || {
            Command::new(&executable)
                .args(["/d", "/q", "/c", "set", "/p", "input="])
                .stdin(Stdio::piped())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .creation_flags(0x08000000)
                .spawn()
                .unwrap()
        };
        let mut first = spawn();
        let mut second = spawn();
        let mut shared_shell = spawn();
        let manager = installation.path().join("nx_main").join("MuMuManager.exe");
        let mut reply = serde_json::json!({
            "0": {"is_process_started": true, "is_android_started": true,
                  "pid": shared_shell.id(), "headless_pid": first.id().to_string(),
                  "adb_host_ip": "127.0.0.1", "adb_port": 1234},
            "1": {"is_process_started": true, "is_android_started": true,
                  "pid": shared_shell.id(), "headless_pid": second.id()},
            "2": {"is_process_started": true, "is_android_started": false,
                  "pid": shared_shell.id()}
        });
        let monitor = InstanceMonitor::default();
        let record = |reply: &Value| {
            monitor.record(
                None,
                &manager,
                parse_instances(&serde_json::to_vec(reply).unwrap()).unwrap(),
            )
        };
        let rows = record(&reply);
        assert_eq!(rows[0].status, "running");
        assert_eq!(rows[1].status, "running");

        first.wait().unwrap();
        shared_shell.wait().unwrap();
        let rows = monitor.current().unwrap();
        assert_eq!(rows[0].status, "stopped");
        assert!(rows[0].adb.is_none());
        assert!(!rows[0].can_start);
        assert_eq!(rows[1].status, "running");
        assert_eq!(rows[2].status, "starting");

        reply["0"] = serde_json::json!({"is_process_started": false, "is_android_started": false});
        assert!(record(&reply)[0].can_start);
        second.wait().unwrap();
        assert_eq!(monitor.current().unwrap()[1].status, "stopped");
    }

    #[test]
    fn launch_reply_checks_manager_errors_even_when_the_command_exited_normally() {
        assert!(check_launch_reply(br#"{"errcode":0}"#).is_ok());
        assert!(check_launch_reply(b"").is_ok());
        assert!(
            check_launch_reply(br#"{"2":{"errcode":"15"}}"#)
                .unwrap_err()
                .contains("15")
        );
    }

    #[test]
    fn only_a_stopped_process_can_be_launched_and_only_ready_android_is_running() {
        let instances = parse_instances(
            br#"{
            "0":{"is_process_started":false,"is_android_started":false},
            "1":{"is_process_started":true,"is_android_started":false},
            "2":{"is_process_started":true,"is_android_started":true}
        }"#,
        )
        .unwrap();
        assert!(instances[0].can_start);
        assert_eq!(instances[1].status, "starting");
        assert!(!instances[1].can_start);
        assert_eq!(instances[2].status, "running");
        assert!(!instances[2].can_start);
    }
}
