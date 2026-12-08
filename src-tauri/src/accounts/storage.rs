use super::{Account, Game, Meter, Notes, Role, Source, Workspace};
use rusqlite::{
    Connection, ToSql, Transaction, TransactionBehavior, params,
    types::{FromSql, FromSqlError, FromSqlResult, ToSqlOutput, ValueRef},
};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::Path,
};
use uuid::Uuid;

crate::storage::sql_text_enum!(Game {
    Genshin => "genshin",
    Starrail => "starrail",
    Arknights => "arknights",
    Reverse1999 => "reverse1999",
});
crate::storage::sql_text_enum!(Source { Manual => "manual", Miyoushe => "miyoushe" });

struct Timestamp(u64);

impl FromSql for Timestamp {
    fn column_result(value: ValueRef<'_>) -> FromSqlResult<Self> {
        let value = value.as_i64()?;
        u64::try_from(value)
            .map(Self)
            .map_err(|_| FromSqlError::OutOfRange(value))
    }
}

impl ToSql for Timestamp {
    fn to_sql(&self) -> rusqlite::Result<ToSqlOutput<'_>> {
        i64::try_from(self.0)
            .map(ToSqlOutput::from)
            .map_err(|error| rusqlite::Error::ToSqlConversionFailure(Box::new(error)))
    }
}

pub(crate) fn import_legacy(transaction: &Transaction<'_>, directory: &Path) -> Result<(), String> {
    let Some(workspace) = crate::storage::read_legacy::<Workspace>(directory, "accounts.json")?
    else {
        return Ok(());
    };
    let ids: BTreeSet<_> = workspace
        .accounts
        .iter()
        .map(|account| account.id)
        .collect();
    if ids.len() != workspace.accounts.len() {
        return Err("无法导入 accounts.json，文件中存在重复的卡片 ID。".into());
    }
    write(transaction, &workspace).map_err(|error| format!("无法导入 accounts.json（{error}）。"))
}

pub(super) fn load(connection: &mut Connection) -> rusqlite::Result<Workspace> {
    let transaction = connection.transaction()?;
    let workspace = read(&transaction)?;
    transaction.commit()?;
    Ok(workspace)
}

pub(super) fn save(connection: &mut Connection, workspace: &Workspace) -> rusqlite::Result<()> {
    let transaction = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
    write(&transaction, workspace)?;
    transaction.commit()
}

fn read(connection: &Connection) -> rusqlite::Result<Workspace> {
    let credentials = connection
        .prepare("SELECT id, encrypted FROM account_connections WHERE encrypted IS NOT NULL")?
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?
        .collect::<rusqlite::Result<_>>()?;
    let mut notes = read_notes(connection)?;
    let accounts = connection.prepare(
        "SELECT id, game, uid, server, server_name, name, level, source, followed, memo, hidden,
                connection_id, profile_at, notes_at, issue
         FROM accounts ORDER BY position, id",
    )?.query_map([], |row| {
        let id = row.get("id")?;
        Ok(Account {
            id,
            role: Role {
                game: row.get("game")?,
                uid: row.get("uid")?,
                server: row.get("server")?,
                server_name: row.get("server_name")?,
                name: row.get("name")?,
                level: row.get("level")?,
            },
            source: row.get("source")?,
            followed: row.get("followed")?,
            memo: row.get("memo")?,
            hidden: row.get("hidden")?,
            connection: row.get("connection_id")?,
            profile_at: row.get::<_, Timestamp>("profile_at")?.0,
            notes_at: row.get::<_, Option<Timestamp>>("notes_at")?.map(|time| time.0),
            issue: row.get("issue")?,
            notes: notes.remove(&id),
        })
    })?.collect::<rusqlite::Result<_>>()?;
    Ok(Workspace {
        accounts,
        credentials,
    })
}

fn read_notes(connection: &Connection) -> rusqlite::Result<BTreeMap<Uuid, Notes>> {
    let mut notes: BTreeMap<Uuid, Notes> = connection.prepare(
        "SELECT account_id, full_at, assignments_ready, reserve_stamina, reserve_full FROM account_notes",
    )?.query_map([], |row| {
        Ok((row.get(0)?, Notes {
            full_at: row.get::<_, Option<Timestamp>>(1)?.map(|time| time.0),
            assignments_ready: row.get(2)?,
            reserve_stamina: row.get(3)?,
            reserve_full: row.get(4)?,
            ..Notes::default()
        }))
    })?.collect::<rusqlite::Result<_>>()?;
    let mut statement =
        connection.prepare("SELECT account_id, kind, current, maximum FROM account_meters")?;
    let mut rows = statement.query([])?;
    while let Some(row) = rows.next()? {
        let id: Uuid = row.get(0)?;
        let note = notes.get_mut(&id).ok_or(rusqlite::Error::InvalidQuery)?;
        let slot = match row.get::<_, String>(1)?.as_str() {
            "stamina" => &mut note.stamina,
            "activity" => &mut note.activity,
            "assignments" => &mut note.assignments,
            "home_coin" => &mut note.home_coin,
            "weekly_activity" => &mut note.weekly_activity,
            "simulated_universe" => &mut note.simulated_universe,
            _ => return Err(rusqlite::Error::InvalidQuery),
        };
        *slot = Some(Meter {
            current: row.get(2)?,
            maximum: row.get(3)?,
        });
    }
    Ok(notes)
}

fn write(transaction: &Transaction<'_>, workspace: &Workspace) -> rusqlite::Result<()> {
    let mut previous = read(transaction)?
        .accounts
        .into_iter()
        .enumerate()
        .map(|(index, account)| (account.id, (index, account)))
        .collect::<BTreeMap<_, _>>();
    let connections: BTreeSet<_> = workspace
        .accounts
        .iter()
        .filter_map(|account| account.connection)
        .collect();
    for id in connections {
        // A legacy card with a missing credential keeps its connection ID so
        // it can still be repaired by signing in again.
        transaction.execute(
            "INSERT INTO account_connections (id, encrypted) VALUES (?1, ?2)
             ON CONFLICT(id) DO UPDATE SET encrypted = excluded.encrypted
             WHERE encrypted IS NOT excluded.encrypted",
            params![id, workspace.credentials.get(&id)],
        )?;
    }
    for (position, account) in workspace.accounts.iter().enumerate() {
        let old = previous.remove(&account.id);
        if old
            .as_ref()
            .is_some_and(|(index, old)| *index == position && old == account)
        {
            continue;
        }
        write_card(transaction, account, position)?;
        if old.as_ref().and_then(|(_, old)| old.notes.as_ref()) != account.notes.as_ref() {
            write_notes(transaction, account.id, account.notes.as_ref())?;
        }
    }
    for id in previous.keys() {
        transaction.execute("DELETE FROM accounts WHERE id = ?1", [id])?;
    }
    transaction.execute(
        "DELETE FROM account_connections
         WHERE NOT EXISTS (SELECT 1 FROM accounts WHERE connection_id = account_connections.id)",
        [],
    )?;
    Ok(())
}

fn write_card(
    transaction: &Transaction<'_>,
    account: &Account,
    position: usize,
) -> rusqlite::Result<()> {
    let role = &account.role;
    let position = i64::try_from(position)
        .map_err(|error| rusqlite::Error::ToSqlConversionFailure(Box::new(error)))?;
    transaction.execute(
        "INSERT INTO accounts (id, position, game, uid, server, server_name, name, level,
            source, followed, memo, hidden, connection_id, profile_at, notes_at, issue)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16)
         ON CONFLICT(id) DO UPDATE SET
            position = excluded.position, game = excluded.game, uid = excluded.uid,
            server = excluded.server, server_name = excluded.server_name,
            name = excluded.name, level = excluded.level, source = excluded.source,
            followed = excluded.followed, memo = excluded.memo, hidden = excluded.hidden,
            connection_id = excluded.connection_id, profile_at = excluded.profile_at,
            notes_at = excluded.notes_at, issue = excluded.issue",
        params![
            account.id,
            position,
            role.game,
            role.uid,
            role.server,
            role.server_name,
            role.name,
            role.level,
            account.source,
            account.followed,
            account.memo,
            account.hidden,
            account.connection,
            Timestamp(account.profile_at),
            account.notes_at.map(Timestamp),
            account.issue
        ],
    )?;
    Ok(())
}

fn write_notes(
    transaction: &Transaction<'_>,
    id: Uuid,
    notes: Option<&Notes>,
) -> rusqlite::Result<()> {
    transaction.execute("DELETE FROM account_notes WHERE account_id = ?1", [id])?;
    let Some(notes) = notes else {
        return Ok(());
    };
    transaction.execute(
        "INSERT INTO account_notes (account_id, full_at, assignments_ready, reserve_stamina, reserve_full)
         VALUES (?1, ?2, ?3, ?4, ?5)",
        params![id, notes.full_at.map(Timestamp), notes.assignments_ready, notes.reserve_stamina, notes.reserve_full],
    )?;
    for (kind, meter) in [
        ("stamina", &notes.stamina),
        ("activity", &notes.activity),
        ("assignments", &notes.assignments),
        ("home_coin", &notes.home_coin),
        ("weekly_activity", &notes.weekly_activity),
        ("simulated_universe", &notes.simulated_universe),
    ] {
        if let Some(meter) = meter {
            transaction.execute(
                "INSERT INTO account_meters (account_id, kind, current, maximum) VALUES (?1, ?2, ?3, ?4)",
                params![id, kind, meter.current, meter.maximum],
            )?;
        }
    }
    Ok(())
}
