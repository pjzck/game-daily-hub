use crate::{
    accounts::{AccountStore, Game, Role},
    genshin_wishes,
    progress::{Progress, ProgressSink, channel_sink, emit},
    starrail_warps,
    storage::Database,
};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;
use tauri::{State, ipc::Channel};
use tokio::sync::Mutex;
use uuid::Uuid;

pub(crate) mod storage;

#[derive(Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Pull {
    pub(crate) id: String,
    pool: String,
    name: String,
    rank: Option<u8>,
    time: String,
}

#[derive(Deserialize, Serialize)]
struct Archive {
    game: Game,
    uid: String,
    pulls: Vec<Pull>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FiveStarHit {
    pub(super) name: String,
    pub(super) pity: usize,
    pub(super) time: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PoolSummary {
    pub(super) pool: String,
    pub(super) total: usize,
    pub(super) five_star: usize,
    pub(super) four_star: usize,
    pub(super) known_rank: usize,
    pub(super) pity: usize,
    pub(super) average_pity: Option<f64>,
    pub(super) five_stars: Vec<FiveStarHit>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Summary {
    game: Game,
    uid: String,
    total: usize,
    five_star: usize,
    known_rank: usize,
    pools: BTreeMap<String, usize>,
    pool_stats: Vec<PoolSummary>,
}

#[derive(Serialize)]
pub struct Page {
    rows: Vec<Pull>,
    total: usize,
}

#[derive(Serialize)]
pub struct Imported {
    archives: Vec<Summary>,
    added: usize,
    duplicates: usize,
    skipped: usize,
}

pub struct GachaStore {
    database: Database,
    online_sync: Mutex<()>,
}

impl GachaStore {
    pub(crate) fn new(database: Database) -> Self {
        Self {
            database,
            online_sync: Mutex::new(()),
        }
    }

    async fn summaries(&self) -> Result<Vec<Summary>, String> {
        self.database
            .run(|connection| storage::summaries(connection))
            .await
    }

    async fn page(
        &self,
        game: Game,
        uid: String,
        pool: Option<String>,
        min_rank: Option<u8>,
        offset: usize,
    ) -> Result<Page, String> {
        self.database
            .run(move |connection| {
                storage::page(connection, game, &uid, pool.as_deref(), min_rank, offset)
            })
            .await
    }
}

fn field(value: &Value, max: usize) -> Option<String> {
    if let Some(text) = value.as_str() {
        let text = text.trim();
        if !text.is_empty() && text.chars().count() <= max && !text.chars().any(char::is_control) {
            return Some(text.to_owned());
        }
    }
    value.as_u64().map(|number| number.to_string())
}

fn pull(game: Game, row: &Value) -> Option<Pull> {
    let id = field(&row["id"], 80)?;
    let time = field(&row["time"], 40)?;
    let mut pool = field(&row["gacha_type"], 16).or_else(|| field(&row["uigf_gacha_type"], 16))?;
    if game == Game::Genshin && pool == "400" {
        pool = "301".to_owned();
    }
    let name = field(&row["name"], 120)
        .or_else(|| field(&row["item_name"], 120))
        .or_else(|| field(&row["item_id"], 20).map(|id| format!("物品 {id}")))?;
    let rank = field(&row["rank_type"], 2)
        .and_then(|value| value.parse::<u8>().ok())
        .filter(|rank| (1..=5).contains(rank));
    Some(Pull {
        id,
        pool,
        name,
        rank,
        time,
    })
}

fn parse_export(data: &Value) -> Result<(Vec<Archive>, usize), String> {
    let mut sections = Vec::new();
    for (key, game) in [("hk4e", Game::Genshin), ("hkrpg", Game::Starrail)] {
        if let Some(roles) = data[key].as_array() {
            sections.extend(roles.iter().map(|role| (game, &role["uid"], &role["list"])));
        }
    }
    if data["list"].is_array() {
        let info = &data["info"];
        let game = if info["srgf_version"].is_string() {
            Some(Game::Starrail)
        } else if info["uigf_version"].is_string() {
            Some(Game::Genshin)
        } else {
            None
        };
        if let Some(game) = game {
            sections.push((game, &info["uid"], &data["list"]));
        }
    }
    let mut archives = Vec::new();
    let mut skipped = 0;
    for (game, uid, records) in sections {
        let Some(records) = records.as_array() else {
            continue;
        };
        let Some(uid) =
            field(uid, 24).filter(|uid| uid.len() <= 24 && uid.bytes().all(|c| c.is_ascii_digit()))
        else {
            skipped += records.len();
            continue;
        };
        let pulls: Vec<_> = records
            .iter()
            .filter_map(|entry| pull(game, entry))
            .collect();
        skipped += records.len() - pulls.len();
        if !pulls.is_empty() {
            archives.push(Archive { game, uid, pulls });
        }
    }
    if archives.is_empty() {
        return Err("未找到有效记录。请导入原神 UIGF 或崩铁 UIGF／SRGF 的 JSON 导出文件。".into());
    }
    Ok((archives, skipped))
}

#[tauri::command]
pub async fn list_gacha(store: State<'_, GachaStore>) -> Result<Vec<Summary>, String> {
    store.summaries().await
}

#[tauri::command]
pub async fn import_gacha(
    content: String,
    store: State<'_, GachaStore>,
) -> Result<Imported, String> {
    import_json(&store, &content).await
}

async fn import_json(store: &GachaStore, content: &str) -> Result<Imported, String> {
    if content.len() > 20 * 1024 * 1024 {
        return Err("请选择 20 MB 以内的抽卡记录文件。".into());
    }
    let parsed = serde_json::from_str(content.trim_start_matches('\u{feff}'))
        .map_err(|_| "无法解析 JSON 文件。")?;
    let (imported, skipped) = parse_export(&parsed)?;
    merge_archives(store, imported, skipped).await
}

#[tauri::command]
pub async fn sync_genshin_wishes(
    id: Uuid,
    on_progress: Channel<Progress>,
    accounts: State<'_, AccountStore>,
    store: State<'_, GachaStore>,
) -> Result<Imported, String> {
    sync_wishes(&accounts, &store, id, &channel_sink(on_progress)).await
}

pub(crate) async fn sync_wishes(
    accounts: &AccountStore,
    store: &GachaStore,
    id: Uuid,
    progress: &ProgressSink,
) -> Result<Imported, String> {
    let _sync = store
        .online_sync
        .try_lock()
        .map_err(|_| "已有祈愿正在同步，请稍后再试。")?;
    let (role, credentials) = accounts.linked_session(id).await?;
    if role.game != Game::Genshin {
        return Err("同步祈愿适用于已连接米游社的原神账号。".into());
    }
    let pulls = genshin_wishes::fetch(&accounts.client, &role, &credentials, progress).await?;
    emit(progress, 5, 5, "正在写入本地记录");
    let archive = Archive {
        game: Game::Genshin,
        uid: role.uid,
        pulls,
    };
    merge_archives(store, vec![archive], 0).await
}

#[tauri::command]
pub async fn sync_starrail_warps(
    uid: String,
    on_progress: Channel<Progress>,
    accounts: State<'_, AccountStore>,
    store: State<'_, GachaStore>,
) -> Result<Imported, String> {
    sync_warps(&accounts.client, &store, &uid, &channel_sink(on_progress)).await
}

async fn sync_warps(
    client: &reqwest::Client,
    store: &GachaStore,
    uid: &str,
    progress: &ProgressSink,
) -> Result<Imported, String> {
    if uid.is_empty() || uid.len() > 24 || !uid.bytes().all(|byte| byte.is_ascii_digit()) {
        return Err("请选择有效的崩铁 UID。".into());
    }
    let _sync = store
        .online_sync
        .try_lock()
        .map_err(|_| "已有抽卡记录正在同步，请稍后再试。")?;
    emit(progress, 0, 6, "正在读取本地跃迁缓存");
    let history = tauri::async_runtime::spawn_blocking(starrail_warps::find_history)
        .await
        .map_err(|_| "无法读取崩铁客户端的跃迁历史缓存。")??;
    let pulls = starrail_warps::fetch(client, &history, uid, progress).await?;
    emit(progress, 6, 6, "正在写入本地记录");
    let archive = Archive {
        game: Game::Starrail,
        uid: uid.to_owned(),
        pulls,
    };
    merge_archives(store, vec![archive], 0).await
}

pub(crate) fn wish_page(role: &Role, rows: &[Value]) -> Result<Vec<Pull>, String> {
    online_page(Game::Genshin, &role.uid, rows)
}

pub(crate) fn online_page(game: Game, uid: &str, rows: &[Value]) -> Result<Vec<Pull>, String> {
    rows.iter()
        .map(|row| {
            if field(&row["uid"], 24).as_deref() != Some(uid) {
                return Err(
                    "抽卡记录的 UID 与所选账号不一致，请在游戏中打开正确账号的历史记录。".into(),
                );
            }
            pull(game, row)
                .filter(|pull| pull.id.bytes().all(|ch| ch.is_ascii_digit()))
                .ok_or_else(|| "接口返回了无法识别的抽卡记录，同步已停止。".into())
        })
        .collect()
}

async fn merge_archives(
    store: &GachaStore,
    imported: Vec<Archive>,
    skipped: usize,
) -> Result<Imported, String> {
    store
        .database
        .run(move |connection| storage::merge(connection, &imported, skipped))
        .await
}

#[cfg(test)]
pub(crate) async fn check_wish_sync(accounts: &AccountStore, id: Uuid) -> (usize, usize) {
    let directory = tempfile::tempdir().expect("isolated wish archive");
    let store = GachaStore::new(crate::storage::open(directory.path()).unwrap());
    let (role, _) = accounts.linked_session(id).await.expect("read linked role");
    let imported = serde_json::json!({"hk4e": [{ "uid": role.uid, "list": [{
        "id": "1", "gacha_type": "301", "name": "本地历史示例", "time": "2020-10-01 00:00:00"
    }]}]});
    let (archives, skipped) = parse_export(&imported).expect("parse existing history");
    merge_archives(&store, archives, skipped)
        .await
        .expect("seed local history");
    let first = sync_wishes(accounts, &store, id, &crate::progress::noop_sink())
        .await
        .expect("first live wish sync");
    let second = sync_wishes(accounts, &store, id, &crate::progress::noop_sink())
        .await
        .expect("second live wish sync");
    assert_eq!(second.added, 0);
    assert_eq!(second.duplicates, first.added + first.duplicates);
    let saved = store.summaries().await.expect("read merged wish history");
    assert_eq!(saved.len(), 1);
    assert_eq!(saved[0].uid, role.uid);
    assert_eq!(saved[0].total, first.added + 1);
    let history = store
        .page(role.game, role.uid, None, None, first.added)
        .await
        .unwrap();
    assert!(history.rows.iter().any(|pull| pull.id == "1"));
    (first.added, second.duplicates)
}

#[tauri::command]
pub async fn gacha_page(
    game: Game,
    uid: String,
    pool: Option<String>,
    min_rank: Option<u8>,
    offset: usize,
    store: State<'_, GachaStore>,
) -> Result<Page, String> {
    store.page(game, uid, pool, min_rank, offset).await
}

#[cfg(test)]
mod starrail_tests {
    use super::*;

    #[test]
    #[ignore = "requires an open Star Rail PC warp history and uses the official live service"]
    fn live_starrail_warp_sync() {
        tauri::async_runtime::block_on(async {
            let directory = tempfile::tempdir().expect("temporary data directory");
            let accounts = AccountStore::open(directory.path().into()).expect("HTTP client");
            let store = GachaStore::new(crate::storage::open(directory.path()).unwrap());
            let uid = starrail_warps::current_uid(&accounts.client)
                .await
                .expect("live history record UID");
            let first = sync_warps(&accounts.client, &store, &uid, &crate::progress::noop_sink())
                .await
                .expect("first live warp sync");
            assert!(first.added > 0, "test requires at least one warp record");
            let second = sync_warps(&accounts.client, &store, &uid, &crate::progress::noop_sink())
                .await
                .expect("repeat live warp sync");
            assert_eq!(second.added, 0, "repeat sync must not duplicate records");
            assert!(second.duplicates >= first.added);
            let archives = store.summaries().await.expect("persisted warp archive");
            assert!(
                archives.len() == 1 && archives[0].game == Game::Starrail && archives[0].uid == uid
            );
            assert_eq!(archives[0].total, first.added);
            println!(
                "Star Rail: {} saved, {} duplicates on repeat, all pages matched the selected UID",
                first.added, second.duplicates
            );
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn json_import_deduplicates_per_game_and_uid_and_pages_by_pool() {
        tauri::async_runtime::block_on(async {
            let directory = tempfile::tempdir().unwrap();
            let store = GachaStore::new(crate::storage::open(directory.path()).unwrap());
            let time = "2026-10-01 12:00:00";
            let pull = |id, pool, rank| {
                json!({
                    "id": id, "gacha_type": pool, "name": "示例", "rank_type": rank, "time": time,
                })
            };
            let large_id = "922337203685477580812";
            let primary = pull(large_id, "400", "5");
            let content = json!({
                "hk4e": [
                    {"uid": "100000001", "list": [
                        primary, pull("99", "301", "3"), pull("101", "302", "4"), primary,
                    ]},
                    {"uid": "100000002", "list": [primary]},
                ],
                "hkrpg": [{"uid": "100000001", "list": [pull(large_id, "11", "5")]}],
            })
            .to_string();
            let imported = import_json(&store, &content).await.unwrap();
            assert_eq!(
                (imported.added, imported.duplicates, imported.skipped),
                (5, 1, 0)
            );
            assert_eq!(imported.archives[0].pools["301"], 2);
            assert_eq!(
                (
                    imported.archives[0].known_rank,
                    imported.archives[0].five_star
                ),
                (3, 1)
            );
            let duplicate = import_json(&store, &content).await.unwrap();
            assert_eq!((duplicate.added, duplicate.duplicates), (0, 6));

            let store = GachaStore::new(crate::storage::open(directory.path()).unwrap());
            let uid = "100000001";
            let page = store
                .page(Game::Genshin, uid.into(), None, None, 0)
                .await
                .unwrap();
            assert_eq!(page.total, 3);
            assert_eq!(
                page.rows
                    .iter()
                    .map(|pull| pull.id.as_str())
                    .collect::<Vec<_>>(),
                [large_id, "101", "99"]
            );
            let page = store
                .page(Game::Genshin, uid.into(), Some("301".into()), None, 1)
                .await
                .unwrap();
            assert_eq!(page.total, 2);
            assert_eq!(page.rows.len(), 1);
            assert_eq!(page.rows[0].id, "99");

            let five_only = store
                .page(Game::Genshin, uid.into(), None, Some(5), 0)
                .await
                .unwrap();
            assert_eq!(five_only.total, 1);
            assert_eq!(five_only.rows[0].id, large_id);

            let four_plus = store
                .page(Game::Genshin, uid.into(), None, Some(4), 0)
                .await
                .unwrap();
            assert_eq!(four_plus.total, 2);

            let summaries = store.summaries().await.unwrap();
            let pool301 = summaries[0]
                .pool_stats
                .iter()
                .find(|stat| stat.pool == "301")
                .expect("pool 301 stats");
            assert_eq!(pool301.total, 2);
            assert_eq!(pool301.five_star, 1);
            assert_eq!(pool301.pity, 0);
            assert_eq!(pool301.average_pity, Some(2.0));
            assert_eq!(pool301.five_stars.len(), 1);
            assert_eq!(pool301.five_stars[0].pity, 2);
        });
    }
}
