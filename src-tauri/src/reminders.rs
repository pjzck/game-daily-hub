use crate::{
    accounts::{Game, now},
    progress::{
        Progress, ProgressSink, channel_sink, describe_http_status, describe_read_error,
        describe_reqwest_error, emit,
    },
};
use chrono::{DateTime, Datelike, FixedOffset, NaiveDate, NaiveDateTime, TimeZone};
use regex::Regex;
use reqwest::Client;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    collections::{BTreeSet, HashSet},
    sync::{
        Arc, LazyLock,
        atomic::{AtomicUsize, Ordering},
    },
    time::Duration,
};
use tauri::ipc::Channel;

const SRA: &str = "https://starrailassistant.top/api/v1/activity";
const WISHES: &str =
    "https://hk4e-api-static.mihoyo.com/common/hk4e_cn/announcement/api/getAnnContent";
const WARPS: &str =
    "https://hkrpg-api-static.mihoyo.com/common/hkrpg_cn/announcement/api/getAnnContent";
const HEADHUNTING: &str = "https://prts.wiki/api.php";
const ARKNIGHTS_NEWS: &str = "https://ak.hypergryph.com/news";
const TAPTAP: &str = "https://www.taptap.cn/app/221062/topic?type=official";
const DAY: i64 = 86_400;
const LIMIT: usize = 3 * 1024 * 1024;
const TIMEOUT_SECS: u64 = 10;

#[derive(Clone, Copy, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Kind {
    Activity,
    Pool,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Reminder {
    title: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    detail: Option<String>,
    start_at: Option<i64>,
    end_at: i64,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct VersionChange {
    title: String,
    at: i64,
    announced: bool,
}

#[derive(Debug, Serialize)]
pub(crate) struct VersionSchedule {
    change: Option<VersionChange>,
    #[serde(skip_serializing_if = "Option::is_none")]
    error: Option<String>,
}

impl VersionSchedule {
    fn from_result(result: Result<Option<VersionChange>, String>) -> Self {
        match result {
            Ok(change) => Self {
                change,
                error: None,
            },
            Err(error) => Self {
                change: None,
                error: Some(error),
            },
        }
    }
}

#[derive(Serialize)]
pub struct Feed {
    game: Game,
    kind: Kind,
    entries: Vec<Reminder>,
    error: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    version: Option<VersionSchedule>,
}

impl Feed {
    fn new(game: Game, kind: Kind, result: Result<Vec<Reminder>, String>, timestamp: i64) -> Self {
        let (mut entries, error) = match result {
            Ok(entries) => (entries, None),
            Err(reason) => (Vec::new(), Some(reason)),
        };
        entries.retain(|entry| {
            entry.end_at > timestamp
                && entry.end_at <= timestamp + 150 * DAY
                && entry.start_at.is_none_or(|start| start < entry.end_at)
        });
        entries.sort_by_key(|entry| entry.end_at);
        let mut seen = HashSet::new();
        entries.retain(|entry| seen.insert((entry.title.clone(), entry.end_at)));
        Self {
            game,
            kind,
            entries,
            error,
            version: None,
        }
    }
}

#[tauri::command]
pub async fn fetch_reminders(on_progress: Channel<Progress>) -> Result<Vec<Feed>, String> {
    let client = Client::builder()
        .https_only(true)
        .redirect(reqwest::redirect::Policy::none())
        .timeout(Duration::from_secs(TIMEOUT_SECS))
        .user_agent("GameDailyHub/0.1 (public game schedules)")
        .build()
        .map_err(|error| format!("无法初始化日程网络客户端（{error}）。"))?;
    Ok(fetch(&client, &channel_sink(on_progress)).await)
}

fn finish_step(progress: &ProgressSink, completed: &AtomicUsize, total: usize, task_label: &str) {
    let done = completed.fetch_add(1, Ordering::SeqCst) + 1;
    emit(progress, done.min(total), total, format!("已完成 {task_label}"));
}

async fn fetch(client: &Client, progress: &ProgressSink) -> Vec<Feed> {
    const TOTAL_TASKS: usize = 11;
    let timestamp = now() as i64;
    let completed = Arc::new(AtomicUsize::new(0));
    emit(progress, 0, TOTAL_TASKS, "正在连接日程来源");

    let arknights_news_job = {
        let client = client.clone();
        let progress = Arc::clone(progress);
        let completed = Arc::clone(&completed);
        tauri::async_runtime::spawn(async move {
            let result = download("明日方舟官网新闻", client.get(ARKNIGHTS_NEWS))
                .await
                .and_then(|body| arknights_version(&body, timestamp));
            finish_step(&progress, &completed, TOTAL_TASKS, "明日方舟版本公告");
            result
        })
    };

    let activity_specs = [
        (Game::Genshin, "ys", "原神活动日程"),
        (Game::Starrail, "sr", "星穹铁道活动日程"),
        (Game::Arknights, "ak", "明日方舟活动日程"),
    ];
    let mut jobs = Vec::new();
    for (game, slug, label) in activity_specs {
        let client = client.clone();
        let progress = Arc::clone(progress);
        let completed = Arc::clone(&completed);
        jobs.push(tauri::async_runtime::spawn(async move {
            let source = format!("星铁助手活动源（{slug}.json）");
            let result = download(&source, client.get(format!("{SRA}/{slug}.json")))
                .await
                .and_then(|body| parse::<ActivitySchedule>(&source, &body));
            let version = matches!(game, Game::Genshin | Game::Starrail).then(|| {
                VersionSchedule::from_result(match &result {
                    Ok(schedule) => Ok(schedule.version_change(timestamp)),
                    Err(error) => Err(error.clone()),
                })
            });
            let mut feed = Feed::new(
                game,
                Kind::Activity,
                result.and_then(|schedule| activities(&source, &schedule.activities)),
                timestamp,
            );
            feed.version = version;
            finish_step(&progress, &completed, TOTAL_TASKS, label);
            feed
        }));
    }

    let pool_specs = [
        (Game::Genshin, "原神卡池"),
        (Game::Starrail, "星穹铁道卡池"),
        (Game::Arknights, "明日方舟卡池"),
    ];
    for (game, label) in pool_specs {
        let client = client.clone();
        let progress = Arc::clone(progress);
        let completed = Arc::clone(&completed);
        jobs.push(tauri::async_runtime::spawn(async move {
            let result = match game {
                Game::Genshin => {
                    let request = client.get(WISHES).query(&[
                        ("game", "hk4e"),
                        ("game_biz", "hk4e_cn"),
                        ("lang", "zh-cn"),
                        ("bundle_id", "hk4e_cn"),
                        ("platform", "pc"),
                        ("region", "cn_gf01"),
                        ("level", "55"),
                        ("uid", "100000000"),
                    ]);
                    download("米哈游原神祈愿公告", request)
                        .await
                        .and_then(|body| wishes(&body))
                }
                Game::Starrail => {
                    let request = client.get(WARPS).query(&[
                        ("game", "hkrpg"),
                        ("game_biz", "hkrpg_cn"),
                        ("lang", "zh-cn"),
                        ("bundle_id", "hkrpg_cn"),
                        ("platform", "pc"),
                        ("region", "prod_gf_cn"),
                        ("level", "30"),
                        ("uid", "11111111"),
                    ]);
                    download("米哈游星铁跃迁公告", request)
                        .await
                        .and_then(|body| warps(&body))
                }
                Game::Arknights => {
                    let request = client.get(HEADHUNTING).query(&[
                        ("action", "query"),
                        ("titles", "卡池一览"),
                        ("prop", "revisions"),
                        ("rvprop", "content"),
                        ("rvslots", "main"),
                        ("format", "json"),
                    ]);
                    download("PRTS Wiki 卡池一览", request)
                        .await
                        .and_then(|body| headhunting(&body))
                }
                _ => unreachable!(),
            };
            finish_step(&progress, &completed, TOTAL_TASKS, label);
            Feed::new(game, Kind::Pool, result, timestamp)
        }));
    }

    let reverse_jobs: Vec<_> = (1..=4usize)
        .map(|page| {
            let client = client.clone();
            let progress = Arc::clone(progress);
            let completed = Arc::clone(&completed);
            tauri::async_runtime::spawn(async move {
                let source = format!("TapTap 公告第 {page} 页");
                let request = client.get(TAPTAP).header(
                    reqwest::header::USER_AGENT,
                    "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 Chrome/131.0.0.0 Safari/537.36",
                );
                let request = if page == 1 {
                    request
                } else {
                    request.query(&[("page", page)])
                };
                let result = download(&source, request)
                    .await
                    .and_then(|body| reverse_schedule(&source, &body, timestamp));
                finish_step(
                    &progress,
                    &completed,
                    TOTAL_TASKS,
                    &format!("重返未来公告 {page}/4"),
                );
                (page, result)
            })
        })
        .collect();

    let mut feeds = Vec::with_capacity(8);
    for job in jobs {
        if let Ok(feed) = job.await {
            feeds.push(feed);
        }
    }

    let arknights_version_result = match arknights_news_job.await {
        Ok(result) => result,
        Err(error) => Err(format!("读取明日方舟版本公告任务失败（{error}）。")),
    };
    if let Some(feed) = feeds
        .iter_mut()
        .find(|feed| feed.game == Game::Arknights && matches!(feed.kind, Kind::Activity))
    {
        feed.version = Some(VersionSchedule::from_result(arknights_version_result));
    }

    let mut reverse_activities = Vec::new();
    let mut reverse_pools = Vec::new();
    let mut reverse_versions = Vec::new();
    let mut failed_pages: Vec<usize> = Vec::new();
    let mut failure_reasons: BTreeSet<String> = BTreeSet::new();
    for job in reverse_jobs {
        match job.await {
            Ok((_page, Ok(schedule))) => {
                reverse_versions.extend(schedule.version);
                for (kind, entry) in schedule.entries {
                    match kind {
                        Kind::Activity => reverse_activities.push(entry),
                        Kind::Pool => reverse_pools.push(entry),
                    }
                }
            }
            Ok((page, Err(error))) => {
                failed_pages.push(page);
                failure_reasons.insert(error);
            }
            Err(error) => {
                failure_reasons.insert(format!("公告读取任务异常（{error}）。"));
            }
        }
    }

    let reverse_error = (!failed_pages.is_empty() || !failure_reasons.is_empty()).then(|| {
        let pages = failed_pages
            .iter()
            .map(ToString::to_string)
            .collect::<Vec<_>>()
            .join("、");
        let reason = failure_reasons.into_iter().next().unwrap_or_default();
        if pages.is_empty() {
            reason
        } else {
            format!("TapTap 第 {pages} 页读取失败：{reason}")
        }
    });

    let mut reverse_version = Some(VersionSchedule {
        change: reverse_versions.into_iter().min_by_key(|change| change.at),
        error: reverse_error.clone(),
    });
    for (kind, entries) in [
        (Kind::Activity, reverse_activities),
        (Kind::Pool, reverse_pools),
    ] {
        let mut feed = Feed::new(Game::Reverse1999, kind, Ok(entries), timestamp);
        if let Some(reason) = &reverse_error {
            feed.error = Some(reason.clone());
        }
        if matches!(kind, Kind::Activity) {
            feed.version = reverse_version.take();
        }
        feeds.push(feed);
    }
    feeds
}

async fn download(source: &str, request: reqwest::RequestBuilder) -> Result<String, String> {
    let response = request
        .send()
        .await
        .map_err(|error| describe_reqwest_error(source, TIMEOUT_SECS, &error))?;
    let status = response.status();
    if !status.is_success() {
        return Err(describe_http_status(source, status));
    }
    let mut response = response;
    let mut bytes = Vec::new();
    while let Some(chunk) = response
        .chunk()
        .await
        .map_err(|error| describe_read_error(source, &error))?
    {
        if bytes.len() + chunk.len() > LIMIT {
            return Err(format!("{source} 响应超过 {} MB 读取上限。", LIMIT / (1024 * 1024)));
        }
        bytes.extend_from_slice(&chunk);
    }
    String::from_utf8(bytes).map_err(|_| format!("{source} 响应不是有效的 UTF-8 文本。"))
}

fn china() -> FixedOffset {
    FixedOffset::east_opt(8 * 3_600).expect("UTC+8 is valid")
}

fn china_time(value: &str) -> Option<i64> {
    if let Ok(date) = DateTime::parse_from_rfc3339(value) {
        return Some(date.timestamp());
    }
    [
        "%Y-%m-%dT%H:%M:%S",
        "%Y-%m-%d %H:%M:%S",
        "%Y-%m-%d %H:%M",
        "%Y/%m/%d %H:%M:%S",
        "%Y/%m/%d %H:%M",
    ]
    .iter()
    .find_map(|format| NaiveDateTime::parse_from_str(value.trim(), format).ok())
    .and_then(|date| china().from_local_datetime(&date).single())
    .map(|date| date.timestamp())
}

fn parse<T: for<'de> Deserialize<'de>>(source: &str, body: &str) -> Result<T, String> {
    serde_json::from_str(body.trim_start_matches('\u{feff}')).map_err(|error| {
        let detail = error.to_string();
        let short = if detail.chars().count() > 100 {
            let prefix: String = detail.chars().take(100).collect();
            format!("{prefix}…")
        } else {
            detail
        };
        format!("{source} 返回的 JSON 格式异常（{short}）。")
    })
}

fn api_error(source: &str, data: &Value) -> String {
    let code = data["retcode"]
        .as_i64()
        .map(|num| num.to_string())
        .or_else(|| data["retcode"].as_str().map(str::to_owned));
    let message = data["message"]
        .as_str()
        .or_else(|| data["msg"].as_str())
        .map(str::trim)
        .filter(|msg| !msg.is_empty());
    match (code, message) {
        (Some(code), Some(msg)) => format!("{source} 返回错误（retcode {code}：{msg}）。"),
        (Some(code), None) => format!("{source} 返回错误（retcode {code}）。"),
        (None, Some(msg)) => format!("{source} 响应缺少 retcode（{msg}）。"),
        (None, None) => format!("{source} 响应缺少有效的 retcode 字段。"),
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ActivityRow {
    name: String,
    start_time: String,
    end_time: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ActivitySchedule {
    version: Option<String>,
    start_time: Option<String>,
    end_time: Option<String>,
    activities: Vec<ActivityRow>,
}

impl ActivitySchedule {
    fn version_change(&self, now: i64) -> Option<VersionChange> {
        let version = self.version.as_deref()?.trim();
        let starts = china_time(self.start_time.as_deref()?)?;
        let ends = china_time(self.end_time.as_deref()?)?;
        if version.is_empty() || starts >= ends {
            return None;
        }
        let (at, title) = if starts > now {
            (starts, format!("{version} 版本"))
        } else {
            (ends, format!("当前 {version} 版本"))
        };
        upcoming_version(title, at, false, now)
    }
}

fn upcoming_version(title: String, at: i64, announced: bool, now: i64) -> Option<VersionChange> {
    (at > now && at <= now + 150 * DAY).then_some(VersionChange {
        title,
        at,
        announced,
    })
}

fn activities(source: &str, rows: &[ActivityRow]) -> Result<Vec<Reminder>, String> {
    let entries: Vec<_> = rows
        .iter()
        .filter_map(|row| {
            Some(Reminder {
                title: row.name.clone(),
                detail: None,
                start_at: Some(china_time(&row.start_time)?),
                end_at: china_time(&row.end_time)?,
            })
        })
        .collect();
    if entries.is_empty() && !rows.is_empty() {
        return Err(format!(
            "{source} 包含 {} 条活动，但日期字段格式无法解析。",
            rows.len()
        ));
    }
    Ok(entries)
}

fn decode_announcement_html(body: &str) -> String {
    let plain = body
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&nbsp;", " ")
        .replace("&amp;", "&")
        .replace('\u{a0}', " ");
    HTML_TAG.replace_all(&plain, " ").into_owned()
}

fn split_wish_title(raw: &str) -> (String, Option<String>) {
    let trimmed = raw.trim();
    let Some((left, right)) = trimmed
        .split_once('：')
        .or_else(|| trimmed.split_once(':'))
    else {
        return (trimmed.to_owned(), None);
    };
    let title = left.trim();
    let detail = right.trim().trim_end_matches(&['！', '!'][..]).trim();
    (
        if title.is_empty() {
            trimmed.to_owned()
        } else {
            title.to_owned()
        },
        (!detail.is_empty()).then(|| detail.to_owned()),
    )
}

fn wishes(body: &str) -> Result<Vec<Reminder>, String> {
    const SOURCE: &str = "米哈游原神祈愿公告";
    let data: Value = parse(SOURCE, body)?;
    if data["retcode"].as_i64() != Some(0) {
        return Err(api_error(SOURCE, &data));
    }
    let data = &data["data"];
    let mut entries = Vec::new();
    let mut has_wish_posts = false;
    let mut has_any_list = false;
    for key in ["list", "pic_list"] {
        let Some(posts) = data[key].as_array() else {
            continue;
        };
        has_any_list = true;
        for post in posts {
            let Some(raw_title) = post["title"].as_str() else {
                continue;
            };
            let Some(raw_content) = post["content"].as_str() else {
                continue;
            };
            let plain = decode_announcement_html(raw_content);
            let Some((_, period)) = plain.split_once("祈愿时间") else {
                continue;
            };
            has_wish_posts = true;
            let period_window: String = period.chars().take(360).collect();
            let Some((start_at, end_at)) =
                WARP_RANGE.captures(&period_window).and_then(|caps| warp_period(&caps))
            else {
                continue;
            };
            let (title, detail) = split_wish_title(raw_title);
            entries.push(Reminder {
                title,
                detail,
                start_at,
                end_at,
            });
        }
    }
    if !has_any_list {
        return Err(format!("{SOURCE} 响应中缺少 list/pic_list 公告列表。"));
    }
    if entries.is_empty() && has_wish_posts {
        return Err("米哈游原神公告中检测到祈愿条目，但未能解析出有效时间段。".into());
    }
    Ok(entries)
}

static PRTS_TIME_RANGE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"(\d{4}-\d{2}-\d{2}\s+\d{2}:\d{2})\s*[~～-]\s*(?:<br\s*/?>\s*|\r?\n\s*)*(\d{4}-\d{2}-\d{2}\s+\d{2}:\d{2})",
    )
    .unwrap()
});
static PRTS_OPERATOR: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\{\{干员头像\|([^|}]+)(?:\|([^}]*))?\}\}").unwrap());
static PRTS_LINK: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\[\[([^\[\]|]+)(?:\|([^\[\]]+))?\]\]").unwrap());
static PRTS_SELECT_COUNT: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"选择(\d+)位").unwrap());

fn parse_wikitable_rows(section: &str) -> Vec<Vec<String>> {
    let mut rows = Vec::new();
    let mut table_depth = 0usize;
    let mut current_row: Option<Vec<String>> = None;

    for line in section.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with("{|") {
            if table_depth >= 1 {
                if let Some(row) = current_row.as_mut() {
                    if let Some(cell) = row.last_mut() {
                        cell.push('\n');
                        cell.push_str(line);
                    }
                }
            }
            table_depth += 1;
            continue;
        }
        if trimmed.starts_with("|}") {
            if table_depth > 1 {
                if let Some(row) = current_row.as_mut() {
                    if let Some(cell) = row.last_mut() {
                        cell.push('\n');
                        cell.push_str(line);
                    }
                }
            }
            table_depth = table_depth.saturating_sub(1);
            continue;
        }
        if table_depth == 0 {
            continue;
        }
        if table_depth > 1 {
            if let Some(row) = current_row.as_mut() {
                if let Some(cell) = row.last_mut() {
                    cell.push('\n');
                    cell.push_str(line);
                }
            }
            continue;
        }
        if trimmed.starts_with("|-") {
            if let Some(row) = current_row.take() {
                if !row.is_empty() {
                    rows.push(row);
                }
            }
            current_row = Some(Vec::new());
            continue;
        }
        if trimmed.starts_with('!') || trimmed.starts_with("|+") || trimmed.starts_with("<!--") {
            continue;
        }
        if let Some(row) = current_row.as_mut() {
            if let Some(rest) = trimmed.strip_prefix('|') {
                row.push(rest.trim().to_owned());
            } else if let Some(cell) = row.last_mut() {
                cell.push('\n');
                cell.push_str(trimmed);
            }
        }
    }
    if let Some(row) = current_row {
        if !row.is_empty() {
            rows.push(row);
        }
    }
    rows
}

fn strip_cell_style_prefix(cell: &str) -> &str {
    let trimmed = cell.trim();
    if let Some((attrs, value)) = trimmed.split_once('|') {
        if !attrs.contains("[[") && !attrs.contains("{{") && attrs.contains('=') {
            return value.trim();
        }
    }
    trimmed
}

fn extract_prts_limited_title(cell: &str) -> String {
    let mut last_title: Option<String> = None;
    for caps in PRTS_LINK.captures_iter(cell) {
        let target = caps[1].trim();
        if target.starts_with("文件:") || target.eq_ignore_ascii_case("File:") || target.starts_with("File:") {
            continue;
        }
        let label = caps.get(2).map_or(target, |m| m.as_str()).trim();
        if !label.is_empty() {
            last_title = Some(label.to_owned());
        }
    }
    let raw = last_title.unwrap_or_else(|| {
        let stripped = PRTS_LINK.replace_all(cell, "");
        HTML_TAG
            .replace_all(&stripped, " ")
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
    });
    let clean = raw.trim();
    if clean.is_empty() {
        "限时寻访".into()
    } else if clean.contains("寻访") || clean.contains("行动") || clean.contains("甄选") {
        clean.to_owned()
    } else {
        format!("限时寻访 · {clean}")
    }
}

fn summarize_operator_cell(star_label: &str, cell: &str) -> Option<String> {
    let mut ops = Vec::new();
    let mut has_shop = false;
    for caps in PRTS_OPERATOR.captures_iter(cell) {
        let name = caps[1].trim();
        if name.is_empty() {
            continue;
        }
        let params = caps.get(2).map_or("", |m| m.as_str());
        let is_limited = params.contains("limited=1");
        let is_shop = params.contains("shop=1") || params.contains("shop2=1");
        if is_shop {
            has_shop = true;
        }
        let label = match (is_limited, is_shop) {
            (true, true) => format!("{name}(限定·进店)"),
            (true, false) => format!("{name}(限定)"),
            (false, true) => format!("{name}(进店)"),
            (false, false) => name.to_owned(),
        };
        ops.push(label);
    }
    if ops.is_empty() {
        return None;
    }
    if let Some(pick) = PRTS_SELECT_COUNT.captures(cell) {
        let pick_count = &pick[1];
        let exchange_note = if cell.contains("凭证区兑换") || has_shop {
            "·含兑换"
        } else {
            ""
        };
        return Some(format!(
            "{star_label} 自选{pick_count}位(共{}位{exchange_note})",
            ops.len()
        ));
    }
    let summary = if ops.len() <= 4 {
        ops.join("/")
    } else {
        format!("{} 等{}位", ops[..3].join("/"), ops.len())
    };
    Some(format!("{star_label} {summary}"))
}

fn format_arknights_pool_detail(six_cell: Option<&str>, five_cell: Option<&str>) -> Option<String> {
    let six = six_cell.and_then(|cell| summarize_operator_cell("6★", cell));
    let five = five_cell.and_then(|cell| summarize_operator_cell("5★", cell));
    let parts: Vec<String> = [six, five].into_iter().flatten().collect();
    (!parts.is_empty()).then(|| parts.join(" · "))
}

fn extract_prts_period(cell: &str) -> Option<(Option<i64>, i64)> {
    let caps = PRTS_TIME_RANGE.captures(cell)?;
    let start = china_time(&caps[1]);
    let end = china_time(&caps[2])?;
    Some((start, end))
}

fn headhunting(body: &str) -> Result<Vec<Reminder>, String> {
    const SOURCE: &str = "PRTS Wiki 卡池一览";
    let data: Value = parse(SOURCE, body)?;
    let pages = data["query"]["pages"]
        .as_object()
        .ok_or_else(|| format!("{SOURCE} 响应缺少 query.pages 对象。"))?;
    let wikitext = pages
        .values()
        .find_map(|page| {
            let rev = page["revisions"].as_array()?.first()?;
            rev["slots"]["main"]["*"]
                .as_str()
                .or_else(|| rev["*"].as_str())
        })
        .ok_or_else(|| format!("{SOURCE} 响应中缺少「卡池一览」页面正文。"))?;

    let mut entries = Vec::new();
    let mut found_section = false;
    let sections: Vec<&str> = wikitext.split("\n==").collect();
    for raw_section in sections {
        let heading_end = raw_section.find("==").unwrap_or(0);
        let section_name = raw_section[..heading_end].trim().trim_start_matches('=');
        let rows = parse_wikitable_rows(raw_section);
        match section_name {
            "限时寻访" => {
                found_section = true;
                for row in rows {
                    if row.len() < 2 {
                        continue;
                    }
                    let Some((start_at, end_at)) = extract_prts_period(&row[1]) else {
                        continue;
                    };
                    let title = extract_prts_limited_title(&row[0]);
                    let detail = format_arknights_pool_detail(
                        row.get(2).map(String::as_str),
                        row.get(3).map(String::as_str),
                    );
                    entries.push(Reminder {
                        title,
                        detail,
                        start_at,
                        end_at,
                    });
                }
            }
            "常驻标准寻访" => {
                found_section = true;
                for row in rows {
                    if row.len() < 3 {
                        continue;
                    }
                    let Some((start_at, end_at)) = extract_prts_period(&row[2]) else {
                        continue;
                    };
                    let seq = strip_cell_style_prefix(&row[0]);
                    let title = if !seq.is_empty() && seq.chars().all(|ch| ch.is_ascii_digit()) {
                        format!("常驻标准寻访 #{seq}")
                    } else if !seq.is_empty() {
                        format!("常驻标准寻访 · {seq}")
                    } else {
                        "常驻标准寻访".into()
                    };
                    let detail = format_arknights_pool_detail(
                        row.get(3).map(String::as_str),
                        row.get(4).map(String::as_str),
                    );
                    entries.push(Reminder {
                        title,
                        detail,
                        start_at,
                        end_at,
                    });
                }
            }
            "常驻中坚寻访&中坚甄选" => {
                found_section = true;
                for row in rows {
                    if row.len() < 3 {
                        continue;
                    }
                    let Some((start_at, end_at)) = extract_prts_period(&row[2]) else {
                        continue;
                    };
                    let seq = strip_cell_style_prefix(&row[0]);
                    let title = if seq.starts_with("甄选") {
                        format!("中坚{seq}")
                    } else if !seq.is_empty() && seq.chars().all(|ch| ch.is_ascii_digit()) {
                        format!("中坚寻访 #{seq}")
                    } else if !seq.is_empty() {
                        format!("中坚寻访 · {seq}")
                    } else {
                        "中坚寻访".into()
                    };
                    let detail = format_arknights_pool_detail(
                        row.get(3).map(String::as_str),
                        row.get(4).map(String::as_str),
                    );
                    entries.push(Reminder {
                        title,
                        detail,
                        start_at,
                        end_at,
                    });
                }
            }
            _ => {}
        }
    }

    if !found_section {
        return Err("PRTS「卡池一览」页面结构已变更，未找到寻访表格章节。".into());
    }
    if entries.is_empty() {
        return Err("PRTS「卡池一览」表格中未解析出任何寻访时间段。".into());
    }
    Ok(entries)
}

static HTML_TAG: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"<[^<>]*>").unwrap());
static WARP_HEADING: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"「([^「」\r\n]{1,85})」\s*(?:角色|光锥|联动)*活动跃迁期间[，,]").unwrap()
});
static WARP_RANGE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(\d{4}/\d{1,2}/\d{1,2}\s+\d{1,2}:\d{2}(?::\d{2})?|\d+(?:\.\d+)?版本更新后)\s*[-－–—~～至]\s*(\d{4}/\d{1,2}/\d{1,2}\s+\d{1,2}:\d{2}(?::\d{2})?)").unwrap()
});

fn warps(body: &str) -> Result<Vec<Reminder>, String> {
    const SOURCE: &str = "米哈游星铁跃迁公告";
    let data: Value = parse(SOURCE, body)?;
    if data["retcode"].as_i64() != Some(0) {
        return Err(api_error(SOURCE, &data));
    }
    let data = &data["data"];
    let mut entries = Vec::new();
    let mut has_warps = false;
    for key in ["list", "pic_list"] {
        let posts = data[key]
            .as_array()
            .ok_or_else(|| format!("{SOURCE} 响应缺少 {key} 数组。"))?;
        for post in posts {
            let Some(title) = post["title"]
                .as_str()
                .filter(|title| title.contains("活动跃迁"))
            else {
                continue;
            };
            let Some(body) = post["content"].as_str() else {
                continue;
            };
            has_warps = true;
            let plain = decode_announcement_html(body);
            let mut headings = WARP_HEADING.captures_iter(&plain).peekable();
            let old_count = entries.len();
            while let Some(heading) = headings.next() {
                let end = headings
                    .peek()
                    .map_or(plain.len(), |next| next.get(0).unwrap().start());
                let section = &plain[heading.get(0).unwrap().end()..end];
                let Some((_, period)) = section.split_once("活动时间") else {
                    continue;
                };
                let Some(period) = WARP_RANGE
                    .captures(period.chars().take(220).collect::<String>().as_str())
                    .and_then(|range| warp_period(&range))
                else {
                    continue;
                };
                entries.push(Reminder {
                    title: heading[1].trim().into(),
                    detail: None,
                    start_at: period.0,
                    end_at: period.1,
                });
            }
            if entries.len() == old_count {
                let mut seen = HashSet::new();
                for range in WARP_RANGE.captures_iter(&plain).take(4) {
                    if let Some((start_at, end_at)) = warp_period(&range)
                        && seen.insert(end_at)
                    {
                        entries.push(Reminder {
                            title: title.into(),
                            detail: None,
                            start_at,
                            end_at,
                        });
                    }
                }
            }
        }
    }
    if entries.is_empty() && has_warps {
        return Err("星穹铁道活动跃迁公告中未解析出有效时间段。".into());
    }
    Ok(entries)
}

fn warp_period(range: &regex::Captures<'_>) -> Option<(Option<i64>, i64)> {
    Some((china_time(&range[1]), china_time(&range[2])?))
}

static TAP_TIME: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"▶+\s*(活动(?:开放|开启)?时间|征集(?:开放|开启)?时间)\s*◀+\s*([^▶◀]+)").unwrap()
});
const TAP_DATE_PATTERN: &str =
    r"(?:(\d{4})[/.年-])?(\d{1,2})[/.月-](\d{1,2})日?\s*(\d{1,2})[:：](\d{2})(?::(\d{2}))?";
static TAP_DATE: LazyLock<Regex> = LazyLock::new(|| Regex::new(TAP_DATE_PATTERN).unwrap());
static TAP_RANGE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
    &format!(r"(?P<start>{TAP_DATE_PATTERN}|(?:版本)?(?:更新|维护)(?:完成)?后)\s*[-－—–~～至]\s*(?P<end>{TAP_DATE_PATTERN})")
).unwrap()
});
static TAP_NAME: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"[「【〖]([^」】〗\n]{1,80})[」】〗]").unwrap());
static ARK_NEWS_ITEM: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r#"\{"cid":"\d+",[^{}]*\}"#).unwrap());
static TAP_MAINTENANCE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"[【〖]维护时间[】〗]\s*([^\r\n]+)").unwrap());

fn arknights_version(html: &str, now: i64) -> Result<Option<VersionChange>, String> {
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct News {
        title: String,
        display_time: i64,
    }

    // The official news page embeds a JSON list in its React server payload.
    let json = html.replace(r#"\""#, "\"");
    let mut posts = ARK_NEWS_ITEM
        .find_iter(&json)
        .filter_map(|item| serde_json::from_str::<News>(item.as_str()).ok())
        .peekable();
    if posts.peek().is_none() {
        return Err("明日方舟官网新闻页面未嵌入预期的公告列表数据。".into());
    }
    Ok(posts
        .filter_map(|post| {
            if !post.title.ends_with("版本更新停机维护公告") {
                return None;
            }
            let time = tap_date(&TAP_DATE.captures(&post.title)?, post.display_time)?;
            upcoming_version("版本更新维护".into(), time, true, now)
        })
        .min_by_key(|change| change.at))
}

fn reverse_version(title: &str, summary: &str, published: i64, now: i64) -> Option<VersionChange> {
    let version = title.strip_suffix("版本更新维护公告")?.trim();
    let range = TAP_MAINTENANCE.captures(summary)?;
    let (start, _) = tap_period(&range[1], published)?;
    upcoming_version(format!("{version}版本"), start?, true, now)
}

struct ReverseSchedule {
    entries: Vec<(Kind, Reminder)>,
    version: Option<VersionChange>,
}

fn reverse_schedule(source: &str, html: &str, now: i64) -> Result<ReverseSchedule, String> {
    let (_, rest) = html
        .split_once("id=\"__NUXT_DATA__\"")
        .ok_or_else(|| format!("{source} 缺少 __NUXT_DATA__ 脚本节点。"))?;
    let (_, rest) = rest
        .split_once('>')
        .ok_or_else(|| format!("{source} 的 __NUXT_DATA__ 标签格式异常。"))?;
    let (payload, _) = rest
        .split_once("</script>")
        .ok_or_else(|| format!("{source} 的 __NUXT_DATA__ 未正常闭合。"))?;
    let rows: Vec<Value> = parse(source, payload)?;
    let reference = |value: &Value| rows.get(value.as_u64()? as usize);
    let mut entries = Vec::new();
    let mut versions = Vec::new();
    let mut official_posts = 0;
    for row in &rows {
        if reference(&row["is_official"]).and_then(Value::as_bool) != Some(true) {
            continue;
        }
        let Some(topic) = reference(&row["topic"]) else {
            continue;
        };
        let Some(title) = reference(&topic["title"]).and_then(Value::as_str) else {
            continue;
        };
        let Some(summary) = reference(&topic["summary"]).and_then(Value::as_str) else {
            continue;
        };
        let Some(published) = reference(&row["publish_time"]).and_then(Value::as_i64) else {
            continue;
        };
        official_posts += 1;
        versions.extend(reverse_version(title, summary, published, now));
        for capture in TAP_TIME.captures_iter(summary) {
            let kind = if capture[1].starts_with("征集") {
                Kind::Pool
            } else {
                Kind::Activity
            };
            let period = capture[2].trim();
            let Some((start, end)) = tap_period(period, published) else {
                continue;
            };
            let prefix = TAP_RANGE
                .find(period)
                .map_or("", |dates| &period[..dates.start()]);
            let name = TAP_NAME
                .captures(prefix)
                .or_else(|| TAP_NAME.captures(title))
                .map_or(title, |name| name.get(1).unwrap().as_str());
            entries.push((
                kind,
                Reminder {
                    title: name.trim().to_owned(),
                    detail: None,
                    start_at: start,
                    end_at: end,
                },
            ));
        }
    }
    if official_posts == 0 {
        return Err(format!("{source} 未解析出任何官方动态条目。"));
    }
    Ok(ReverseSchedule {
        entries,
        version: versions.into_iter().min_by_key(|change| change.at),
    })
}

fn tap_period(period: &str, published: i64) -> Option<(Option<i64>, i64)> {
    let parts = TAP_RANGE.captures(period)?;
    let start = TAP_DATE
        .captures(&parts["start"])
        .and_then(|date| tap_date(&date, published));
    let end = tap_date(&TAP_DATE.captures(&parts["end"])?, published)?;
    Some((start, end))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn version_calendar_counts_down_to_the_next_boundary() {
        let data: ActivitySchedule = parse(
            "test",
            r#"{"version":"7.2","startTime":"2026-11-04T06:00:00","endTime":"2026-12-16T06:00:00","activities":[]}"#,
        )
        .unwrap();
        let start = china_time("2026-11-04T06:00:00").unwrap();
        let end = china_time("2026-12-16T06:00:00").unwrap();
        assert_eq!(data.version_change(start - 1).unwrap().at, start);
        assert_eq!(data.version_change(start).unwrap().at, end);
        assert!(data.version_change(end).is_none());
    }

    #[test]
    fn only_large_version_maintenance_announcements_supply_a_countdown() {
        let now = china_time("2026-10-31T12:00:00").unwrap();
        let published = now - 86_400;
        let html = format!(
            r#"{{\"cid\":\"1\",\"title\":\"10月31日16:00闪断更新公告\",\"displayTime\":{published}}}
               {{\"cid\":\"2\",\"title\":\"[明日方舟]11月01日06:00版本更新停机维护公告\",\"displayTime\":{published}}}"#
        );
        let arknights = arknights_version(&html, now).unwrap().unwrap();
        assert!(arknights.announced);
        assert_eq!(arknights.at, china_time("2026-11-01T06:00:00").unwrap());
        let summary = "【维护时间】\n2026/11/5 6:00 - 2026/11/5 10:00";
        assert!(reverse_version("4.1版本维护补偿公告", summary, published, now).is_none());
        assert_eq!(
            reverse_version(
                "4.1「亚特兰蒂斯谋杀案」版本更新维护公告",
                summary,
                published,
                now
            )
            .unwrap()
            .at,
            china_time("2026-11-05T06:00:00").unwrap()
        );
    }

    #[test]
    fn taptap_dates_use_beijing_time_and_handle_new_year() {
        let published = china_time("2026-12-30T12:00:00").unwrap();
        assert_eq!(
            tap_period("12/31 5:00 - 1/15 4:59", published),
            Some((
                Some(china_time("2026-12-31T05:00:00").unwrap()),
                china_time("2027-01-15T04:59:00").unwrap()
            ))
        );
        assert_eq!(
            tap_period("版本更新后—2027-01-15 4:59", published),
            Some((None, china_time("2027-01-15T04:59:00").unwrap()))
        );
        assert!(tap_period("12/31 - 1/15", published).is_none());
    }

    #[test]
    fn warp_pools_in_the_same_announcement_keep_their_own_deadlines() {
        let payload = serde_json::json!({"retcode": 0, "data": {
            "list": [], "pic_list": [{"title": "版本活动跃迁", "content":
                "<p>「甲」角色活动跃迁期间，</p><table><tr><td>活动时间</td></tr><tr><td>4.7版本更新后 - &lt;t&gt;2026/12/22 15:00:00&lt;/t&gt;</td></tr></table><p>「乙」光锥活动跃迁期间，</p><table><tr><td>活动时间</td></tr><tr><td>2026/11/11 11:00:00 - 2026/12/02 11:59:00</td></tr></table>"
            }]
        }});
        let entries = warps(&payload.to_string()).unwrap();
        assert_eq!(entries.len(), 2);
        assert_eq!(entries[0].title, "甲");
        assert_eq!(
            entries[0].end_at,
            china_time("2026-12-22T15:00:00").unwrap()
        );
        assert_eq!(entries[1].title, "乙");
        assert_eq!(
            entries[1].end_at,
            china_time("2026-12-02T11:59:00").unwrap()
        );
    }

    #[test]
    fn genshin_wishes_parse_character_weapon_chronicled_and_skip_non_wishes() {
        let payload = serde_json::json!({
            "retcode": 0,
            "data": {
                "list": [
                    {
                        "title": "全新内容一览：角色·祈愿·武器·地区·剧情等",
                        "content": "<p>版本活动总览</p>"
                    },
                    {
                        "title": "「华黍由仪」祈愿：「驹隙隐泉·兹白(岩)」概率UP！",
                        "content": "<table><tr><td>祈愿时间</td></tr><tr><td>7.2版本更新后 ~ 2026/12/15 14:59</td></tr></table>"
                    },
                    {
                        "title": "「神铸赋形」祈愿：「单手剑·朏魄含光」「弓·霜结的誓金枝」概率UP！",
                        "content": "<table><tr><td>祈愿时间</td></tr><tr><td>2026/11/24 18:00 ~ &lt;t&gt;2026/12/15 14:59&lt;/t&gt;</td></tr></table>"
                    },
                    {
                        "title": "「炎天铸名」祈愿：集录祈愿开启！",
                        "content": "<table><tr><td>祈愿时间</td></tr><tr><td>2026/11/24 18:00 ~ 2026/12/15 14:59</td></tr></table>"
                    },
                    {
                        "title": "「巡历雪境，凝铸锋锐」活动：新手自选邀请「奔行世间」常驻祈愿5星角色",
                        "content": "<p>〓活动时间〓 7.2版本更新后至7.x版本结束前</p>"
                    }
                ],
                "pic_list": []
            }
        });
        let entries = wishes(&payload.to_string()).unwrap();
        assert_eq!(entries.len(), 3);
        assert_eq!(entries[0].title, "「华黍由仪」祈愿");
        assert_eq!(
            entries[0].detail.as_deref(),
            Some("「驹隙隐泉·兹白(岩)」概率UP")
        );
        assert_eq!(entries[0].start_at, None);
        assert_eq!(
            entries[0].end_at,
            china_time("2026-12-15 14:59").unwrap()
        );
        assert_eq!(entries[1].title, "「神铸赋形」祈愿");
        assert_eq!(
            entries[1].start_at,
            Some(china_time("2026-11-24 18:00").unwrap())
        );
        assert_eq!(entries[2].title, "「炎天铸名」祈愿");
        assert_eq!(entries[2].detail.as_deref(), Some("集录祈愿开启"));
    }

    #[test]
    fn prts_headhunting_parses_all_banner_types_including_nested_selections() {
        let wikitext = r#"
==限时寻访==
{| class="wikitable"
|-
|[[文件:惊奇幻想夜.jpg|400px|link=寻访模拟/惊奇幻想夜]]<br/>[[寻访模拟/惊奇幻想夜|惊奇幻想夜]]
|2026-12-02 07:00~<br/>2026-12-16 03:59
|{{干员头像|莫菲丝}}
|{{干员头像|杏仁}}{{干员头像|罗兰}}
|-
|[[文件:将雪投火.JPG|400px]]<br/>[[将雪投火|【限定寻访·庆典】将雪投火]]
|2026-11-01 12:00~<br/>2026-11-15 03:59
|{{干员头像|塔露拉|limited=1}}{{干员头像|冻河}}
|{{干员头像|奥尔佳}}
|-
|[[文件:定向甄选08.JPG]]<br/>[[寻访模拟/定向甄选08|定向甄选08]]
|2026-09-29 16:00~<br/>2026-10-13 03:59
|
{| class="wikitable mw-collapsible mw-collapsed"
! 可甄选6★干员
|-
| {{干员头像|Mon3tr}}{{干员头像|真言}}{{干员头像|锏}}{{干员头像|烛煌}}
|}
※可从甄选列表中选择3位作为出率提升对象
|
{| class="wikitable mw-collapsible mw-collapsed"
! 可甄选5★干员
|-
| {{干员头像|明椒}}{{干员头像|渡桥}}{{干员头像|寻澜}}{{干员头像|吉星}}
|}
※可从甄选列表中选择3位作为出率提升对象
|}
==常驻标准寻访==
{| class="wikitable"
|-
|199
|[[文件:干员轮换卡池199.jpg]]
|2026-12-03 04:00~<br/>2026-12-17 03:59
|{{干员头像|仇白|shop=1}}{{干员头像|司霆惊蛰}}
|{{干员头像|温米|shop=1}}{{干员头像|阿兰娜}}{{干员头像|蒂比}}
|}
==常驻中坚寻访&中坚甄选==
{| class="wikitable"
|-
|78
|[[文件:中坚干员轮换卡池78.jpg]]
|2026-11-26 04:00~<br/>2026-12-10 03:59
|{{干员头像|山|shop2=1}}{{干员头像|黑键}}
|{{干员头像|卡夫卡|shop2=1}}{{干员头像|布洛卡}}{{干员头像|拉普兰德}}
|-
|style="background: linear-gradient(90deg, #74d9ff80, transparent);"|甄选15
|[[文件:中坚甄选15.JPG]]
|2026-11-12 04:00~<br/>2026-11-26 03:59
|
{| class="wikitable mw-collapsible mw-collapsed"
! 可甄选6★干员
|-
| {{干员头像|安洁莉娜}}{{干员头像|夜莺}}{{干员头像|陈}}
|}
※可从甄选列表中选择2位作为出率提升对象，再从中选择1位进入高级凭证区/通用凭证区兑换
|
{| class="wikitable mw-collapsible mw-collapsed"
! 可甄选5★干员
|-
| {{干员头像|白面鸮}}{{干员头像|临光}}
|}
※可从甄选列表中选择3位作为出率提升对象，再从中选择1位进入高级凭证区/通用凭证区兑换
|}
"#;
        let payload = serde_json::json!({
            "query": {
                "pages": {
                    "1806": {
                        "revisions": [{
                            "slots": { "main": { "*": wikitext } }
                        }]
                    }
                }
            }
        });
        let entries = headhunting(&payload.to_string()).unwrap();
        assert_eq!(entries.len(), 6);
        assert_eq!(entries[0].title, "限时寻访 · 惊奇幻想夜");
        assert_eq!(
            entries[0].detail.as_deref(),
            Some("6★ 莫菲丝 · 5★ 杏仁/罗兰")
        );
        assert_eq!(entries[1].title, "【限定寻访·庆典】将雪投火");
        assert_eq!(
            entries[1].detail.as_deref(),
            Some("6★ 塔露拉(限定)/冻河 · 5★ 奥尔佳")
        );
        assert_eq!(entries[2].title, "定向甄选08");
        assert_eq!(
            entries[2].detail.as_deref(),
            Some("6★ 自选3位(共4位) · 5★ 自选3位(共4位)")
        );
        assert_eq!(entries[3].title, "常驻标准寻访 #199");
        assert_eq!(
            entries[3].detail.as_deref(),
            Some("6★ 仇白(进店)/司霆惊蛰 · 5★ 温米(进店)/阿兰娜/蒂比")
        );
        assert_eq!(entries[4].title, "中坚寻访 #78");
        assert_eq!(
            entries[4].detail.as_deref(),
            Some("6★ 山(进店)/黑键 · 5★ 卡夫卡(进店)/布洛卡/拉普兰德")
        );
        assert_eq!(entries[5].title, "中坚甄选15");
        assert_eq!(
            entries[5].detail.as_deref(),
            Some("6★ 自选2位(共3位·含兑换) · 5★ 自选3位(共2位·含兑换)")
        );
    }

    #[test]
    fn parser_errors_include_concrete_diagnostics() {
        let bad_json = parse::<Value>("PRTS Wiki", "{invalid").unwrap_err();
        assert!(bad_json.contains("PRTS Wiki"));
        assert!(bad_json.contains("JSON"));

        let api_err = wishes(r#"{"retcode": -1001, "message": "param invalid"}"#).unwrap_err();
        assert!(api_err.contains("-1001"));
        assert!(api_err.contains("param invalid"));

        let missing_section = headhunting(
            r#"{"query":{"pages":{"1":{"revisions":[{"slots":{"main":{"*":"==其他=="}}}]}}}}"#,
        )
        .unwrap_err();
        assert!(missing_section.contains("卡池一览"));
    }

    #[test]
    #[ignore = "hits live domestic schedule APIs (miHoYo & PRTS Wiki)"]
    fn live_reminders_fetch_succeeds_for_genshin_and_arknights_pools() {
        tauri::async_runtime::block_on(async {
            let client = Client::builder()
                .https_only(true)
                .redirect(reqwest::redirect::Policy::none())
                .timeout(Duration::from_secs(10))
                .user_agent("GameDailyHub/0.1 (public game schedules)")
                .build()
                .unwrap();
            let feeds = fetch(&client, &crate::progress::noop_sink()).await;
            let genshin_pool = feeds
                .iter()
                .find(|f| f.game == Game::Genshin && matches!(f.kind, Kind::Pool))
                .expect("genshin pool feed");
            assert!(
                genshin_pool.error.is_none(),
                "genshin pool error: {:?}",
                genshin_pool.error
            );
            assert!(
                !genshin_pool.entries.is_empty(),
                "expected active genshin banners"
            );
            let ak_pool = feeds
                .iter()
                .find(|f| f.game == Game::Arknights && matches!(f.kind, Kind::Pool))
                .expect("arknights pool feed");
            assert!(
                ak_pool.error.is_none(),
                "arknights pool error: {:?}",
                ak_pool.error
            );
            assert!(
                !ak_pool.entries.is_empty(),
                "expected active arknights banners"
            );
            println!("Genshin pools: {:?}", genshin_pool.entries);
            println!("Arknights pools: {:?}", ak_pool.entries);
        });
    }
}

fn tap_date(date: &regex::Captures<'_>, published: i64) -> Option<i64> {
    let fallback = china().timestamp_opt(published, 0).single()?.year();
    let year = date
        .get(1)
        .and_then(|year| year.as_str().parse::<i32>().ok());
    let month = date[2].parse().ok()?;
    let day = date[3].parse().ok()?;
    let hour = date[4].parse().ok()?;
    let minute = date[5].parse().ok()?;
    let second = date
        .get(6)
        .and_then(|sec| sec.as_str().parse().ok())
        .unwrap_or(0);
    [fallback, fallback + 1, fallback - 1]
        .into_iter()
        .filter(|&candidate| year.is_none_or(|year| candidate == year))
        .filter_map(|year| {
            let time =
                NaiveDate::from_ymd_opt(year, month, day)?.and_hms_opt(hour, minute, second)?;
            Some(china().from_local_datetime(&time).single()?.timestamp())
        })
        .min_by_key(|&timestamp| timestamp.abs_diff(published))
}
