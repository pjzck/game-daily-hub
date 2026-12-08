use crate::automation_tools::{LaunchSettings, Tool};
use serde::Serialize;
use tauri::State;

#[derive(Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GameUpdate {
    installed_version: Option<String>,
    available_update: Option<String>,
    pre_download: Option<String>,
    issue: Option<String>,
}

#[tauri::command]
pub async fn check_game_update(
    tool: Tool,
    settings: State<'_, LaunchSettings>,
) -> Result<GameUpdate, String> {
    #[cfg(windows)]
    {
        Ok(windows::check(windows::installation(tool, &settings).await?).await)
    }
    #[cfg(not(windows))]
    {
        let _ = (tool, settings);
        Err("PC 游戏更新检测支持 Windows。".into())
    }
}

#[tauri::command]
pub async fn open_game_launcher(
    tool: Tool,
    settings: State<'_, LaunchSettings>,
) -> Result<(), String> {
    #[cfg(windows)]
    {
        let path = windows::installation(tool, &settings)
            .await?
            .launcher
            .ok_or("未找到这个安装对应的启动器，请从开始菜单打开原启动器。")?;
        tauri::async_runtime::spawn_blocking(move || {
            crate::automation_tools::windows_launcher::open_executable(&path, "启动器")
        })
        .await
        .map_err(|_| "无法打开启动器。")?
    }
    #[cfg(not(windows))]
    {
        let _ = (tool, settings);
        Err("PC 游戏启动器支持 Windows。".into())
    }
}

#[cfg(windows)]
mod windows {
    use super::GameUpdate;
    use crate::automation_tools::{
        LaunchSettings, Tool,
        windows_launcher::{PcGameInstallation, ini_value, pc_game_installation},
    };
    use serde::Deserialize;
    use std::time::Duration;

    const NO_FORMAT: &str = "无法识别 HoYoPlay 返回的版本信息。";

    #[derive(Deserialize)]
    struct Response {
        retcode: i32,
        data: Option<BranchList>,
    }

    #[derive(Deserialize)]
    struct BranchList {
        game_branches: Vec<GameBranches>,
    }

    #[derive(Deserialize)]
    struct GameBranches {
        game: GameId,
        main: Option<Tag>,
        pre_download: Option<Tag>,
    }

    #[derive(Deserialize)]
    struct GameId {
        biz: String,
    }

    #[derive(Deserialize)]
    struct Tag {
        tag: Option<String>,
    }

    pub(super) async fn installation(
        tool: Tool,
        settings: &LaunchSettings,
    ) -> Result<PcGameInstallation, String> {
        let manual = settings.path(tool).await?;
        tauri::async_runtime::spawn_blocking(move || pc_game_installation(tool, manual))
            .await
            .map_err(|_| "无法读取本机游戏安装。")?
    }

    pub(super) async fn check(install: PcGameInstallation) -> GameUpdate {
        let mut status = GameUpdate {
            installed_version: install
                .executable
                .parent()
                .and_then(|directory| ini_value(&directory.join("config.ini"), "game_version"))
                .filter(|value| version(value).is_some()),
            ..GameUpdate::default()
        };
        let Some(installed) = status.installed_version.as_deref().and_then(version) else {
            status.issue = Some("无法从游戏目录读取本地版本。".into());
            return status;
        };
        let Some(edition) = install.edition else {
            status.issue = Some("未找到该安装的 HoYoPlay 区服记录。".into());
            return status;
        };
        match fetch_branches(edition)
            .await
            .and_then(|branches| compare(installed, branches))
        {
            Ok((update, pre_download)) => {
                status.available_update = update;
                status.pre_download = pre_download;
            }
            Err(error) => status.issue = Some(error),
        }
        status
    }

    async fn fetch_branches(edition: &str) -> Result<GameBranches, String> {
        let (host, launcher, language) = if edition.ends_with("_global") {
            ("sg-hyp-api.hoyoverse.com", "VYTpXlbWo8", "en-us")
        } else {
            ("hyp-api.mihoyo.com", "jGHBHlcOq1", "zh-cn")
        };
        // Current releases and pre-downloads live in the branch manifest.
        let client = reqwest::Client::builder()
            .https_only(true)
            .redirect(reqwest::redirect::Policy::none())
            .timeout(Duration::from_secs(8))
            .build()
            .map_err(|error| format!("无法初始化 HoYoPlay 连接（{error}）。"))?;
        let response = client
            .get(format!(
                "https://{host}/hyp/hyp-connect/api/getGameBranches"
            ))
            .query(&[("launcher_id", launcher), ("language", language)])
            .send()
            .await
            .map_err(|error| crate::progress::describe_reqwest_error("HoYoPlay 更新接口", 8, &error))?;
        let status = response.status();
        if !status.is_success() {
            return Err(crate::progress::describe_http_status("HoYoPlay 更新接口", status));
        }
        let response = response
            .json::<Response>()
            .await
            .map_err(|error| format!("{NO_FORMAT}（{error}）"))?;
        if response.retcode != 0 {
            return Err(format!("HoYoPlay 返回错误（retcode {}）。", response.retcode));
        }
        response
            .data
            .ok_or_else(|| NO_FORMAT.to_owned())?
            .game_branches
            .into_iter()
            .find(|branches| branches.game.biz == edition)
            .ok_or_else(|| format!("HoYoPlay 未返回区服「{edition}」的更新信息。"))
    }

    fn version(value: &str) -> Option<[u32; 4]> {
        let mut parts = value.split('.');
        let mut numbers = [0; 4];
        numbers[0] = parts.next()?.parse().ok()?;
        numbers[1] = parts.next()?.parse().ok()?;
        for number in &mut numbers[2..] {
            if let Some(part) = parts.next() {
                *number = part.parse().ok()?;
            }
        }
        parts.next().is_none().then_some(numbers)
    }

    type AvailableVersions = (Option<String>, Option<String>);

    fn compare(
        installed: [u32; 4],
        branches: GameBranches,
    ) -> Result<AvailableVersions, String> {
        let main = branches
            .main
            .and_then(|branch| branch.tag)
            .ok_or_else(|| NO_FORMAT.to_owned())?;
        let release = version(&main).ok_or_else(|| NO_FORMAT.to_owned())?;
        let pre_download = match branches.pre_download.and_then(|branch| branch.tag) {
            Some(tag) if !tag.is_empty() => {
                let preview = version(&tag).ok_or_else(|| NO_FORMAT.to_owned())?;
                (preview > release.max(installed)).then_some(tag)
            }
            _ => None,
        };
        Ok(((release > installed).then_some(main), pre_download))
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        fn compare_manifest(installed: &str, preview: &str) -> AvailableVersions {
            let json = format!(
                r#"{{"game":{{"biz":"hk4e_cn"}},"main":{{"tag":"7.10.0"}},"pre_download":{preview}}}"#
            );
            compare(
                version(installed).unwrap(),
                serde_json::from_str(&json).unwrap(),
            )
            .unwrap()
        }

        #[test]
        fn offers_numeric_release_updates_and_separate_pre_downloads() {
            let preview = r#"{"tag":"7.11.0"}"#;
            assert_eq!(
                compare_manifest("7.9.0", preview),
                (Some("7.10.0".into()), Some("7.11.0".into()))
            );
            assert_eq!(
                compare_manifest("7.10.0", preview),
                (None, Some("7.11.0".into()))
            );
            assert_eq!(compare_manifest("7.10.0", "null"), (None, None));
            assert_eq!(compare_manifest("7.11.0", preview), (None, None));
        }

        #[test]
        fn a_missing_release_cannot_be_reported_as_up_to_date() {
            let branches = serde_json::from_str(
                r#"{"game":{"biz":"hk4e_cn"},"main":null,"pre_download":null}"#,
            )
            .unwrap();
            assert!(compare(version("7.10.0").unwrap(), branches).is_err());
            assert!(version("7.10.preview").is_none());
        }
    }
}
