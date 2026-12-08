use crate::{
    battle_records::{self, BattleRecords},
    community,
    progress::{Progress, ProgressSink, channel_sink, emit},
    protected,
    storage::Database,
};
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    time::{Duration, SystemTime, UNIX_EPOCH},
};
use tauri::{State, ipc::Channel};
use tokio::sync::Mutex;
use uuid::Uuid;

pub(crate) mod storage;

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Game {
    Genshin,
    Starrail,
    Arknights,
    Reverse1999,
}

#[derive(Clone, Copy, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Source {
    Manual,
    Miyoushe,
}

#[derive(Clone, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Role {
    pub game: Game,
    pub uid: String,
    pub server: String,
    pub server_name: String,
    pub name: String,
    pub level: Option<u32>,
}

impl Role {
    fn matches(&self, other: &Self) -> bool {
        !self.uid.is_empty()
            && self.game == other.game
            && self.uid == other.uid
            && self.server == other.server
    }
}

#[derive(Clone, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Meter {
    pub current: u32,
    pub maximum: u32,
}

#[derive(Clone, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Notes {
    pub stamina: Option<Meter>,
    pub activity: Option<Meter>,
    pub full_at: Option<u64>,
    pub assignments: Option<Meter>,
    pub assignments_ready: Option<u32>,
    pub home_coin: Option<Meter>,
    pub reserve_stamina: Option<u32>,
    pub reserve_full: Option<bool>,
    pub weekly_activity: Option<Meter>,
    pub simulated_universe: Option<Meter>,
}

#[derive(Clone, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Account {
    pub id: Uuid,
    pub role: Role,
    pub source: Source,
    #[serde(default = "followed_by_default")]
    pub followed: bool,
    #[serde(default)]
    pub memo: String,
    #[serde(default)]
    pub hidden: bool,
    pub connection: Option<Uuid>,
    pub profile_at: u64,
    pub notes_at: Option<u64>,
    pub notes: Option<Notes>,
    pub issue: Option<String>,
}

fn followed_by_default() -> bool {
    true
}

#[derive(Deserialize)]
#[serde(
    tag = "type",
    rename_all = "snake_case",
    rename_all_fields = "camelCase"
)]
pub enum CardChange {
    Follow { followed: bool },
    Memo { memo: String },
    Visibility { hidden: bool },
    Swap { other_id: Uuid },
    Move { target_id: Uuid },
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ManualInput {
    id: Option<Uuid>,
    role: Role,
    stamina: Option<Meter>,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Credentials {
    pub secret: String,
    pub device_id: String,
    pub device_extra: String,
}

#[derive(Default, Deserialize, Serialize)]
struct Workspace {
    accounts: Vec<Account>,
    credentials: BTreeMap<Uuid, Vec<u8>>,
}

impl Workspace {
    fn credentials_for(&self, connection: Uuid) -> Result<Credentials, String> {
        let encrypted = self
            .credentials
            .get(&connection)
            .ok_or("凭据缺失，请更新连接。")?;
        serde_json::from_slice(&protected::transform(encrypted, false)?)
            .map_err(|_| "凭据无法读取，请更新连接。".into())
    }
}

pub struct AccountStore {
    database: Database,
    operation: Mutex<()>,
    pub(crate) client: reqwest::Client,
}

impl AccountStore {
    pub(crate) fn new(database: Database) -> Result<Self, reqwest::Error> {
        Ok(Self {
            database,
            operation: Mutex::new(()),
            client: reqwest::Client::builder()
                .https_only(true)
                .redirect(reqwest::redirect::Policy::none())
                .timeout(Duration::from_secs(10))
                .user_agent("GameDailyHub/0.1")
                .build()?,
        })
    }

    #[cfg(test)]
    pub(crate) fn open(directory: std::path::PathBuf) -> Result<Self, String> {
        Self::new(crate::storage::open(&directory)?).map_err(|error| error.to_string())
    }

    pub(crate) async fn linked_session(&self, id: Uuid) -> Result<(Role, Credentials), String> {
        let _guard = self.operation.lock().await;
        linked_session(&self.read().await?, id)
    }

    async fn read(&self) -> Result<Workspace, String> {
        self.database.run(storage::load).await
    }

    async fn save(&self, workspace: Workspace) -> Result<Vec<Account>, String> {
        self.database
            .run(move |connection| {
                storage::save(connection, &workspace)?;
                Ok(workspace.accounts)
            })
            .await
    }
}

pub fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

#[tauri::command]
pub async fn list_accounts(store: State<'_, AccountStore>) -> Result<Vec<Account>, String> {
    let _guard = store.operation.lock().await;
    Ok(store.read().await?.accounts)
}

#[tauri::command]
pub async fn get_battle_records(
    id: Uuid,
    on_progress: Channel<Progress>,
    store: State<'_, AccountStore>,
) -> Result<BattleRecords, String> {
    let sink = channel_sink(on_progress);
    let (role, credentials) = store.linked_session(id).await?;
    battle_records::fetch(&store.client, &credentials, &role, &sink).await
}

fn linked_session(workspace: &Workspace, id: Uuid) -> Result<(Role, Credentials), String> {
    let account = workspace
        .accounts
        .iter()
        .find(|account| account.id == id)
        .ok_or("找不到这张账号卡片。")?;
    let connection = account
        .connection
        .filter(|_| account.source == Source::Miyoushe)
        .ok_or("请先连接该角色的米游社账号。")?;
    Ok((account.role.clone(), workspace.credentials_for(connection)?))
}

#[tauri::command]
pub async fn update_account_card(
    id: Uuid,
    change: CardChange,
    store: State<'_, AccountStore>,
) -> Result<Vec<Account>, String> {
    let _guard = store.operation.lock().await;
    let mut workspace = store.read().await?;
    update_card(&mut workspace.accounts, id, change)?;
    store.save(workspace).await
}

fn update_card(accounts: &mut [Account], id: Uuid, change: CardChange) -> Result<(), String> {
    let index = accounts
        .iter()
        .position(|entry| entry.id == id)
        .ok_or("找不到这张账号卡片。")?;
    match change {
        CardChange::Follow { followed } => accounts[index].followed = followed,
        CardChange::Memo { memo } => {
            let memo = memo.trim();
            if memo.encode_utf16().count() > 240 {
                return Err("账号备注最多 240 字。".into());
            }
            accounts[index].memo = memo.to_owned();
        }
        CardChange::Visibility { hidden } => accounts[index].hidden = hidden,
        CardChange::Swap { other_id } => {
            let other = accounts
                .iter()
                .position(|entry| entry.id == other_id)
                .ok_or("找不到要交换的卡片。")?;
            accounts.swap(index, other);
        }
        CardChange::Move { target_id } => {
            let target = accounts
                .iter()
                .position(|entry| entry.id == target_id)
                .ok_or("找不到排序目标卡片。")?;
            if index < target {
                accounts[index..=target].rotate_left(1);
            } else if index > target {
                accounts[target..=index].rotate_right(1);
            }
        }
    }
    Ok(())
}

#[tauri::command]
pub async fn save_manual_account(
    input: ManualInput,
    store: State<'_, AccountStore>,
) -> Result<Vec<Account>, String> {
    let _guard = store.operation.lock().await;
    let mut workspace = store.read().await?;
    let mut role = input.role;
    role.name = role.name.trim().to_owned();
    role.uid = role.uid.trim().to_owned();
    role.server = role.server.trim().to_owned();
    role.server_name = role.server.clone();
    if role.name.is_empty() || role.name.chars().count() > 60 {
        return Err("请输入 1 到 60 个字符的账号名称。".into());
    }
    if role.uid.len() > 24 || !role.uid.bytes().all(|c| c.is_ascii_digit()) {
        return Err("UID 请输入数字。".into());
    }
    if role.server.chars().count() > 40 {
        return Err("区服名称不能超过 40 个字符。".into());
    }
    if input
        .stamina
        .as_ref()
        .is_some_and(|meter| meter.maximum == 0)
    {
        return Err("体力上限需要大于零。".into());
    }
    let id = input.id.unwrap_or_else(Uuid::new_v4);
    if workspace
        .accounts
        .iter()
        .any(|account| account.id != id && account.role.matches(&role))
    {
        return Err("该游戏、区服和 UID 已经存在。".into());
    }
    let account = Account {
        id,
        role,
        source: Source::Manual,
        followed: followed_by_default(),
        memo: String::new(),
        hidden: false,
        connection: None,
        profile_at: now(),
        notes_at: input.stamina.as_ref().map(|_| now()),
        notes: input.stamina.map(|stamina| Notes {
            stamina: Some(stamina),
            ..Notes::default()
        }),
        issue: None,
    };
    match input.id {
        Some(id) => {
            let existing = workspace
                .accounts
                .iter_mut()
                .find(|entry| entry.id == id && entry.source == Source::Manual)
                .ok_or("找不到要编辑的手动账号。")?;
            *existing = Account {
                followed: existing.followed,
                memo: std::mem::take(&mut existing.memo),
                hidden: existing.hidden,
                ..account
            };
        }
        None => workspace.accounts.push(account),
    }
    store.save(workspace).await
}

#[tauri::command]
pub async fn remove_account(
    id: Uuid,
    store: State<'_, AccountStore>,
) -> Result<Vec<Account>, String> {
    let _guard = store.operation.lock().await;
    let mut workspace = store.read().await?;
    let account = workspace
        .accounts
        .iter()
        .find(|account| account.id == id)
        .ok_or("账号已移除。")?;
    if let Some(connection) = account.connection {
        workspace
            .accounts
            .retain(|entry| entry.connection != Some(connection));
        workspace.credentials.remove(&connection);
    } else {
        workspace.accounts.retain(|entry| entry.id != id);
    }
    store.save(workspace).await
}

#[tauri::command]
pub async fn connect_accounts(
    credentials: Credentials,
    existing_id: Option<Uuid>,
    store: State<'_, AccountStore>,
) -> Result<Vec<Account>, String> {
    connect(&store, credentials, existing_id).await
}

pub(crate) async fn connect(
    store: &AccountStore,
    mut credentials: Credentials,
    existing_id: Option<Uuid>,
) -> Result<Vec<Account>, String> {
    credentials.secret = credentials.secret.trim().to_owned();
    credentials.device_id = credentials.device_id.trim().to_owned();
    credentials.device_extra = credentials.device_extra.trim().to_owned();
    community::validate_credentials(&credentials)?;
    let source = Source::Miyoushe;

    let _guard = store.operation.lock().await;
    let mut workspace = store.read().await?;
    let roles = community::roles(&store.client, &credentials).await?;
    if roles.is_empty() {
        return Err("社区账号下没有找到本期支持的已绑定角色。".into());
    }
    let connection = if let Some(id) = existing_id {
        let existing = workspace.accounts.iter().find(|entry| entry.id == id);
        let existing = existing.ok_or("找不到要更新连接的账号。")?;
        if existing.source != source || !roles.iter().any(|role| role.matches(&existing.role)) {
            return Err("这份凭据未返回要更新的角色，请检查登录账号。".into());
        }
        existing.connection.ok_or("该账号没有社区连接。")?
    } else {
        workspace
            .accounts
            .iter()
            .find(|entry| {
                entry.source == source && roles.iter().any(|role| role.matches(&entry.role))
            })
            .and_then(|entry| entry.connection)
            .unwrap_or_else(Uuid::new_v4)
    };
    let bytes = serde_json::to_vec(&credentials).map_err(|_| "无法保存凭据。")?;
    let encrypted = protected::transform(&bytes, true)?;
    apply_roles(
        &mut workspace,
        &store.client,
        connection,
        &credentials,
        roles,
        None,
    )
    .await;
    workspace.credentials.insert(connection, encrypted);
    store.save(workspace).await
}

#[tauri::command]
pub async fn refresh_account(
    id: Uuid,
    on_progress: Channel<Progress>,
    store: State<'_, AccountStore>,
) -> Result<Vec<Account>, String> {
    let sink = channel_sink(on_progress);
    let _guard = store.operation.lock().await;
    let mut workspace = store.read().await?;
    refresh_one(&store.client, &mut workspace, id, &sink).await?;
    emit(&sink, 2, 3, "正在保存本地数据");
    let saved = store.save(workspace).await?;
    emit(&sink, 3, 3, "刷新完成");
    Ok(saved)
}

async fn refresh_one(
    client: &reqwest::Client,
    workspace: &mut Workspace,
    id: Uuid,
    progress: &ProgressSink,
) -> Result<(), String> {
    let index = workspace
        .accounts
        .iter()
        .position(|entry| entry.id == id)
        .ok_or("找不到这张账号卡片。")?;
    let account = &workspace.accounts[index];
    let role_name = account.role.name.clone();
    let connection = account
        .connection
        .filter(|_| account.source == Source::Miyoushe)
        .ok_or("请先连接该角色的米游社账号。")?;
    emit(progress, 0, 3, format!("正在验证「{role_name}」连接"));
    let profile = async {
        let credentials = workspace.credentials_for(connection)?;
        let roles = community::roles(client, &credentials).await?;
        let single_role = roles
            .iter()
            .filter(|role| role.game == account.role.game)
            .count()
            == 1;
        let role = roles
            .into_iter()
            .find(|role| role.matches(&account.role))
            .ok_or("本次未返回该角色，已保留上次数据。")?;
        Ok::<_, String>((role, credentials, single_role))
    }
    .await;
    emit(progress, 1, 3, format!("正在刷新「{role_name}」便笺"));
    let account = &mut workspace.accounts[index];
    match profile {
        Ok((role, credentials, single_role)) => {
            let profile_at = now();
            let result = community::notes(client, &credentials, &role, single_role).await;
            account.role = role;
            apply_notes(account, profile_at, result);
        }
        Err(error) => account.issue = Some(error),
    }
    Ok(())
}

struct AccountRefreshTracker<'a> {
    sink: &'a ProgressSink,
    completed: usize,
    total: usize,
}

#[tauri::command]
pub async fn refresh_accounts(
    on_progress: Channel<Progress>,
    store: State<'_, AccountStore>,
) -> Result<Vec<Account>, String> {
    let sink = channel_sink(on_progress);
    let _guard = store.operation.lock().await;
    let mut workspace = store.read().await?;
    let connections: std::collections::BTreeSet<Uuid> = workspace
        .accounts
        .iter()
        .filter_map(|account| account.connection)
        .collect();
    if connections.is_empty() {
        return Ok(workspace.accounts);
    }
    let linked_count = workspace
        .accounts
        .iter()
        .filter(|account| account.connection.is_some())
        .count();
    let mut tracker = AccountRefreshTracker {
        sink: &sink,
        completed: 0,
        total: connections.len() + linked_count,
    };
    emit(sink_ref(&tracker), 0, tracker.total, "准备刷新米游社账号");
    for connection in connections {
        let cached_for_conn = workspace
            .accounts
            .iter()
            .filter(|entry| entry.connection == Some(connection))
            .count();
        if let Err(error) = refresh_connection(
            &store.client,
            &mut workspace,
            connection,
            Some(&mut tracker),
            cached_for_conn,
        )
        .await
        {
            for account in workspace
                .accounts
                .iter_mut()
                .filter(|entry| entry.connection == Some(connection))
            {
                account.issue = Some(error.clone());
            }
            tracker.completed = (tracker.completed + 1 + cached_for_conn).min(tracker.total);
            emit(
                tracker.sink,
                tracker.completed,
                tracker.total,
                "账号连接检查完成",
            );
        }
    }
    emit(tracker.sink, tracker.total, tracker.total, "正在保存本地数据");
    store.save(workspace).await
}

fn sink_ref<'a>(tracker: &AccountRefreshTracker<'a>) -> &'a ProgressSink {
    tracker.sink
}

async fn refresh_connection(
    client: &reqwest::Client,
    workspace: &mut Workspace,
    connection: Uuid,
    mut tracker: Option<&mut AccountRefreshTracker<'_>>,
    cached_for_conn: usize,
) -> Result<(), String> {
    if let Some(state) = tracker.as_deref_mut() {
        emit(
            state.sink,
            state.completed,
            state.total,
            "正在获取米游社角色列表",
        );
    }
    let credentials = workspace.credentials_for(connection)?;
    let roles = community::roles(client, &credentials).await?;
    if let Some(state) = tracker.as_deref_mut() {
        state.completed += 1;
        let delta = roles.len() as isize - cached_for_conn as isize;
        state.total = (state.total as isize + delta).max(state.completed as isize) as usize;
        emit(
            state.sink,
            state.completed,
            state.total,
            format!("已获取 {} 个角色", roles.len()),
        );
    }
    apply_roles(
        workspace,
        client,
        connection,
        &credentials,
        roles,
        tracker,
    )
    .await;
    Ok(())
}

async fn apply_roles(
    workspace: &mut Workspace,
    client: &reqwest::Client,
    connection: Uuid,
    credentials: &Credentials,
    roles: Vec<Role>,
    mut tracker: Option<&mut AccountRefreshTracker<'_>>,
) {
    for account in workspace
        .accounts
        .iter_mut()
        .filter(|entry| entry.connection == Some(connection))
    {
        account.issue = Some("本次未返回该角色，已保留上次数据。".into());
    }
    let profile_at = now();
    let genshin_roles = roles
        .iter()
        .filter(|role| role.game == Game::Genshin)
        .count();
    let starrail_roles = roles
        .iter()
        .filter(|role| role.game == Game::Starrail)
        .count();
    for role in roles {
        if let Some(state) = tracker.as_deref_mut() {
            emit(
                state.sink,
                state.completed,
                state.total,
                format!("正在刷新「{}」", role.name),
            );
        }
        let role_name = role.name.clone();
        let single_role = match role.game {
            Game::Genshin => genshin_roles == 1,
            Game::Starrail => starrail_roles == 1,
            _ => false,
        };
        let result = community::notes(client, credentials, &role, single_role).await;
        let existing = workspace
            .accounts
            .iter_mut()
            .find(|entry| entry.role.matches(&role));
        let account = if let Some(entry) = existing {
            entry.role = role;
            entry
        } else {
            workspace.accounts.push(Account {
                id: Uuid::new_v4(),
                role,
                source: Source::Miyoushe,
                followed: followed_by_default(),
                memo: String::new(),
                hidden: false,
                connection: Some(connection),
                profile_at,
                notes_at: None,
                notes: None,
                issue: None,
            });
            workspace.accounts.last_mut().expect("just pushed account")
        };
        if account.source == Source::Manual {
            account.notes = None;
            account.notes_at = None;
        }
        account.source = Source::Miyoushe;
        account.connection = Some(connection);
        apply_notes(account, profile_at, result);
        if let Some(state) = tracker.as_deref_mut() {
            state.completed = (state.completed + 1).min(state.total);
            emit(
                state.sink,
                state.completed,
                state.total,
                format!("已刷新「{role_name}」"),
            );
        }
    }
}

fn apply_notes(account: &mut Account, profile_at: u64, result: Result<Notes, String>) {
    account.profile_at = profile_at;
    match result {
        Ok(notes) => {
            account.notes = Some(notes);
            account.notes_at = Some(now());
            account.issue = None;
        }
        Err(error) => account.issue = Some(error),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::fs;

    #[test]
    #[ignore = "uses local signed-in roles and the live MiYouShe service"]
    fn live_wishes_and_single_account_refresh() {
        tauri::async_runtime::block_on(async {
            let directory =
                std::env::var_os("GAME_DAILY_HUB_DATA_DIR").expect("app data directory");
            let store = AccountStore::open(directory.into()).expect("create HTTP client");
            let mut workspace = store.read().await.expect("read linked roles");
            let mut added = 0;
            for game in [Game::Genshin, Game::Starrail] {
                let id = workspace
                    .accounts
                    .iter()
                    .rev()
                    .find(|card| card.source == Source::Miyoushe && card.role.game == game)
                    .expect("linked game role")
                    .id;
                let before = serde_json::to_value(&workspace.accounts).unwrap();
                refresh_one(&store.client, &mut workspace, id, &crate::progress::noop_sink())
                    .await
                    .expect("refresh one role");
                let after = serde_json::to_value(&workspace.accounts).unwrap();
                for (index, card) in workspace.accounts.iter().enumerate() {
                    if card.id != id {
                        assert!(before[index] == after[index], "a different card changed");
                        continue;
                    }
                    assert!(card.issue.is_none(), "{game:?}: {:?}", card.issue);
                    let notes = card.notes.as_ref().expect("received notes");
                    assert!(notes.assignments.is_some(), "missing assignment slots");
                    match game {
                        Game::Genshin => assert!(notes.home_coin.is_some(), "missing home coin"),
                        Game::Starrail => {
                            assert!(notes.reserve_stamina.is_some(), "missing reserve stamina")
                        }
                        _ => unreachable!(),
                    }
                    println!("{game:?}: single refresh isolated, additional notes received");
                }
                if game == Game::Genshin {
                    let (new, duplicates) = crate::gacha::check_wish_sync(&store, id).await;
                    println!(
                        "Genshin wishes: {new} new on first sync, {duplicates} duplicates on second sync"
                    );
                    added += new;
                }
            }
            assert!(
                added > 0,
                "need a role with recent wish history to exercise deduplication"
            );
        });
    }

    #[test]
    #[ignore = "uses a local signed-in account and the live MiYouShe service"]
    fn fetch_live_battle_records() {
        tauri::async_runtime::block_on(async {
            let directory = std::env::var_os("GAME_DAILY_HUB_DATA_DIR")
                .expect("set GAME_DAILY_HUB_DATA_DIR to the signed-in app's data directory");
            let store = AccountStore::open(directory.into()).expect("create HTTP client");
            let workspace = store.read().await.expect("read accounts");
            for game in [Game::Genshin, Game::Starrail] {
                let mut accounts = workspace
                    .accounts
                    .iter()
                    .filter(|entry| entry.source == Source::Miyoushe && entry.role.game == game)
                    .peekable();
                assert!(accounts.peek().is_some(), "no linked {game:?} role");
                for account in accounts {
                    let (role, credentials) =
                        linked_session(&workspace, account.id).expect("load signed-in role");
                    let records =
                        battle_records::fetch(&store.client, &credentials, &role, &crate::progress::noop_sink())
                            .await
                            .expect("fetch battle records");
                    let data = serde_json::to_value(records).unwrap();
                    for mode in data["modes"].as_array().unwrap() {
                        let status = mode["status"].as_str().unwrap();
                        let periods = mode["seasons"].as_array().map_or(0, Vec::len);
                        let summaries = mode["seasons"]
                            .as_array()
                            .into_iter()
                            .flatten()
                            .flat_map(|season| season["groups"].as_array().into_iter().flatten())
                            .filter(|group| {
                                group["hasRecord"] == true
                                    && group["metrics"]
                                        .as_array()
                                        .is_some_and(|metrics| !metrics.is_empty())
                            })
                            .count();
                        println!(
                            "{}: {status}, {periods} periods, {summaries} summaries",
                            mode["mode"]
                        );
                        assert_ne!(status, "error", "{}", mode["message"]);
                    }
                }
            }
        });
    }

    #[test]
    fn legacy_cards_keep_local_preferences_on_disk() {
        tauri::async_runtime::block_on(async {
            let directory = tempfile::tempdir().unwrap();
            let role = json!({ "game": "genshin", "uid": "100000001", "server": "cn_gf01", "serverName": "示例", "name": "示例", "level": 10 });
            let ids = [Uuid::new_v4(), Uuid::new_v4(), Uuid::new_v4()];
            let accounts =
                ids.map(|id| json!({ "id": id, "role": role, "source": "manual", "profileAt": 1 }));
            fs::write(
                directory.path().join("accounts.json"),
                json!({ "accounts": accounts, "credentials": {} }).to_string(),
            )
            .unwrap();

            let store = AccountStore::open(directory.path().to_path_buf()).unwrap();
            let mut workspace = store.read().await.unwrap();
            assert!(workspace.accounts.iter().all(|account| account.followed));
            assert!(
                workspace
                    .accounts
                    .iter()
                    .all(|account| !account.hidden && account.memo.is_empty())
            );
            update_card(
                &mut workspace.accounts,
                ids[0],
                CardChange::Follow { followed: false },
            )
            .unwrap();
            update_card(
                &mut workspace.accounts,
                ids[0],
                CardChange::Swap { other_id: ids[2] },
            )
            .unwrap();
            update_card(
                &mut workspace.accounts,
                ids[2],
                CardChange::Move { target_id: ids[0] },
            )
            .unwrap();
            update_card(
                &mut workspace.accounts,
                ids[2],
                CardChange::Move { target_id: ids[0] },
            )
            .unwrap();
            update_card(
                &mut workspace.accounts,
                ids[0],
                CardChange::Visibility { hidden: true },
            )
            .unwrap();
            update_card(
                &mut workspace.accounts,
                ids[0],
                CardChange::Memo {
                    memo: " 主号\n周末清体力 ".into(),
                },
            )
            .unwrap();
            store.save(workspace).await.unwrap();

            let store = AccountStore::open(directory.path().to_path_buf()).unwrap();
            let mut saved = store.read().await.unwrap().accounts;
            assert_eq!(
                saved.iter().map(|account| account.id).collect::<Vec<_>>(),
                [ids[1], ids[2], ids[0]]
            );
            assert!(!saved[2].followed);
            assert!(saved[2].hidden);
            assert_eq!(saved[2].memo, "主号\n周末清体力");
            update_card(&mut saved, ids[0], CardChange::Visibility { hidden: false }).unwrap();
            update_card(&mut saved, ids[0], CardChange::Memo { memo: " ".into() }).unwrap();
            assert!(!saved[2].hidden);
            assert!(saved[2].memo.is_empty());
        });
    }

    #[test]
    #[ignore = "uses a local signed-in account and the live MiYouShe service"]
    fn refresh_live_miyoushe_accounts() {
        tauri::async_runtime::block_on(async {
            let directory = std::env::var_os("GAME_DAILY_HUB_DATA_DIR")
                .expect("set GAME_DAILY_HUB_DATA_DIR to the signed-in app's data directory");
            let store = AccountStore::open(directory.into()).expect("create HTTP client");
            let mut workspace = store.read().await.expect("read accounts");
            let connections: Vec<_> = workspace.credentials.keys().copied().collect();
            assert!(!connections.is_empty(), "no signed-in accounts");
            let mut complete = true;
            for connection in connections {
                refresh_connection(&store.client, &mut workspace, connection, None, 0)
                    .await
                    .expect("refresh connected roles");
                for account in workspace
                    .accounts
                    .iter()
                    .filter(|entry| entry.connection == Some(connection))
                {
                    let game = account.role.game;
                    if let Some(issue) = &account.issue {
                        println!("{game:?}: {issue}");
                        complete = false;
                    } else {
                        let stamina = account
                            .notes
                            .as_ref()
                            .and_then(|notes| notes.stamina.as_ref())
                            .expect("returned stamina");
                        println!("{game:?}: {}/{}", stamina.current, stamina.maximum);
                    }
                }
            }
            assert!(complete, "some real-time notes could not be refreshed");
        });
    }
}
