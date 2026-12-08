mod sqlite;

use rusqlite::TransactionBehavior;
pub(crate) use sqlite::Database;
use std::{fs, io::ErrorKind, path::Path};

const FILE_NAME: &str = "game-daily-hub.sqlite3";
const SCHEMA_V1: &str = include_str!("schema_v1.sql");
const SCHEMA_V2: &str = include_str!("schema_v2.sql");

pub(crate) fn open(directory: &Path) -> Result<Database, String> {
    fs::create_dir_all(directory).map_err(|error| format!("无法创建应用数据目录（{error}）。"))?;
    let mut connection = Database::connect(&directory.join(FILE_NAME))
        .map_err(|error| format!("无法打开本地数据库（{error}）。"))?;
    let schema_error = |error| format!("无法初始化本地数据库（{error}）。");
    let transaction = connection
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .map_err(schema_error)?;
    let version: i32 = transaction
        .pragma_query_value(None, "user_version", |row| row.get(0))
        .map_err(schema_error)?;
    match version {
        0 => {
            transaction.execute_batch(SCHEMA_V1).map_err(schema_error)?;
            crate::accounts::storage::import_legacy(&transaction, directory)?;
            crate::gacha::storage::import_legacy(&transaction, directory)?;
            crate::automation_tools::storage::import_legacy(&transaction, directory)?;
        }
        1 | 2 => {}
        _ => return Err("此数据库版本较新，请使用匹配的 Game Daily Hub 版本。".into()),
    }
    if version < 2 {
        transaction.execute_batch(SCHEMA_V2).map_err(schema_error)?;
        transaction
            .pragma_update(None, "user_version", 2)
            .map_err(schema_error)?;
    }
    transaction.commit().map_err(schema_error)?;
    Ok(Database::new(connection))
}

pub(crate) fn read_legacy<T: serde::de::DeserializeOwned>(
    directory: &Path,
    file: &str,
) -> Result<Option<T>, String> {
    let bytes = match fs::read(directory.join(file)) {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(None),
        Err(_) => return Err(format!("无法读取旧数据文件 {file}。")),
    };
    serde_json::from_slice(&bytes).map(Some).map_err(|error| {
        format!(
            "无法导入旧数据文件 {file}（第 {} 行，第 {} 列）。",
            error.line(),
            error.column()
        )
    })
}

macro_rules! sql_text_enum {
    ($type:ident { $($variant:ident => $key:literal),+ $(,)? }) => {
        impl rusqlite::ToSql for $type {
            fn to_sql(&self) -> rusqlite::Result<rusqlite::types::ToSqlOutput<'_>> {
                Ok(rusqlite::types::ToSqlOutput::from(match self {
                    $(Self::$variant => $key,)+
                }))
            }
        }

        impl rusqlite::types::FromSql for $type {
            fn column_result(value: rusqlite::types::ValueRef<'_>) -> rusqlite::types::FromSqlResult<Self> {
                match value.as_str()? {
                    $($key => Ok(Self::$variant),)+
                    _ => Err(rusqlite::types::FromSqlError::Other("未知的数据库枚举值".into())),
                }
            }
        }
    };
}

pub(crate) use sql_text_enum;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        accounts::Game,
        automation_tools::{LaunchSettings, Tool},
    };
    use serde_json::json;
    use uuid::Uuid;

    const FIRST_CARD: Uuid = Uuid::from_u128(1);
    const SECOND_CARD: Uuid = Uuid::from_u128(2);
    const CONNECTION: Uuid = Uuid::from_u128(3);
    const LAUNCHER: &str = "D:/Example/原神/YuanShen.exe";
    const PULL_ID: &str = "900719925474099311";

    fn seed_legacy(directory: &Path) {
        let account = |id, game, uid, memo| {
            json!({
                "id": id, "role": { "game": game, "uid": uid,
                    "server": "example", "serverName": "示例区服", "name": "示例账号", "level": 29 },
                "source": "miyoushe", "connection": CONNECTION, "profileAt": 1, "notesAt": 2,
                "notes": { "stamina": { "current": 120, "maximum": 200 }, "reserveFull": false },
                "followed": false, "hidden": true, "memo": memo,
            })
        };
        fs::write(
            directory.join("accounts.json"),
            json!({
                "credentials": { (CONNECTION.to_string()): [12, 0, 255, 32] },
                "accounts": [
                    account(SECOND_CARD, "starrail", "200000001", "副号"),
                    account(FIRST_CARD, "genshin", "100000001", "主号"),
                ],
            })
            .to_string(),
        )
        .unwrap();
        let pull = json!({
            "id": PULL_ID, "pool": "301", "name": "示例", "rank": 5,
            "time": "2026-10-01 00:00:00",
        });
        fs::write(
            directory.join("gacha.json"),
            json!([{
                "game": "genshin", "uid": "100000001", "pulls": [pull, pull],
            }])
            .to_string(),
        )
        .unwrap();
        fs::write(
            directory.join("launchers.json"),
            json!({ "genshin": LAUNCHER }).to_string(),
        )
        .unwrap();
    }

    #[test]
    fn imports_all_legacy_files_exactly_once_and_preserves_the_backups() {
        tauri::async_runtime::block_on(async {
            let directory = tempfile::tempdir().unwrap();
            seed_legacy(directory.path());
            let files = ["accounts.json", "gacha.json", "launchers.json"];
            let backups = files.map(|name| fs::read(directory.path().join(name)).unwrap());
            let database = open(directory.path()).unwrap();
            for (name, content) in files.into_iter().zip(backups) {
                assert_eq!(fs::read(directory.path().join(name)).unwrap(), content);
            }
            let launchers = LaunchSettings::new(database.clone());
            assert_eq!(
                launchers.path(Tool::Genshin).await.unwrap(),
                Some(LAUNCHER.into())
            );
            let cards = database.run(|connection| {
                let mut statement = connection.prepare(
                    "SELECT id, game, connection_id, memo, followed, hidden FROM accounts ORDER BY position",
                )?;
                statement.query_map([], |row| {
                    Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?,
                        row.get(4)?, row.get(5)?))
                })?.collect::<rusqlite::Result<Vec<(Uuid, Game, Uuid, String, bool, bool)>>>()
            }).await.unwrap();
            assert_eq!(
                cards,
                [
                    (
                        SECOND_CARD,
                        Game::Starrail,
                        CONNECTION,
                        "副号".into(),
                        false,
                        true
                    ),
                    (
                        FIRST_CARD,
                        Game::Genshin,
                        CONNECTION,
                        "主号".into(),
                        false,
                        true
                    ),
                ]
            );
            database.run(|connection| {
                let encrypted: Vec<u8> = connection.query_row(
                    "SELECT encrypted FROM account_connections WHERE id = ?1",
                    [CONNECTION], |row| row.get(0),
                )?;
                assert_eq!(encrypted, [12, 0, 255, 32]);
                let stamina: (u32, u32) = connection.query_row(
                    "SELECT current, maximum FROM account_meters WHERE account_id = ?1 AND kind = 'stamina'",
                    [FIRST_CARD], |row| Ok((row.get(0)?, row.get(1)?)),
                )?;
                assert_eq!(stamina, (120, 200));
                Ok(())
            }).await.unwrap();
            drop(launchers);
            drop(database);
            // Even a subsequently unreadable legacy backup is outside the normal open path.
            for file in files {
                fs::write(directory.path().join(file), b"broken old backup").unwrap();
            }
            open(directory.path())
                .unwrap()
                .run(|connection| {
                    let pull: String =
                        connection
                            .query_row("SELECT record_id FROM gacha_pulls", [], |row| row.get(0))?;
                    assert_eq!(pull, PULL_ID);
                    let count: u32 =
                        connection
                            .query_row("SELECT count(*) FROM gacha_pulls", [], |row| row.get(0))?;
                    assert_eq!(count, 1);
                    Ok(())
                })
                .await
                .unwrap();
        });
    }

    #[test]
    fn upgrades_a_v1_database_and_preserves_existing_records() {
        tauri::async_runtime::block_on(async {
            let directory = tempfile::tempdir().unwrap();
            let path = directory.path().join(FILE_NAME);
            let connection = Database::connect(&path).unwrap();
            connection.execute_batch(SCHEMA_V1).unwrap();
            connection
                .execute(
                    "INSERT INTO launcher_paths VALUES ('genshin', ?1)",
                    [LAUNCHER],
                )
                .unwrap();
            connection.pragma_update(None, "user_version", 1).unwrap();
            drop(connection);

            let database = open(directory.path()).unwrap();
            let launchers = LaunchSettings::new(database.clone());
            assert_eq!(
                launchers.path(Tool::Genshin).await.unwrap(),
                Some(LAUNCHER.into())
            );
            database
                .run(|connection| {
                    let version: i32 =
                        connection.pragma_query_value(None, "user_version", |row| row.get(0))?;
                    assert_eq!(version, 2);
                    let count: i32 =
                        connection.query_row("SELECT count(*) FROM ledger_entries", [], |row| {
                            row.get(0)
                        })?;
                    assert_eq!(count, 0);
                    Ok(())
                })
                .await
                .unwrap();
        });
    }

    #[test]
    fn rolls_back_earlier_imports_when_the_last_file_fails_and_can_retry() {
        let directory = tempfile::tempdir().unwrap();
        seed_legacy(directory.path());
        let invalid = b"{invalid legacy launcher JSON";
        let launchers = directory.path().join("launchers.json");
        fs::write(&launchers, invalid).unwrap();
        assert!(
            open(directory.path())
                .err()
                .unwrap()
                .contains("launchers.json")
        );
        assert_eq!(fs::read(&launchers).unwrap(), invalid);
        let connection = Database::connect(&directory.path().join(FILE_NAME)).unwrap();
        let version: i32 = connection
            .pragma_query_value(None, "user_version", |row| row.get(0))
            .unwrap();
        assert_eq!(version, 0);
        let tables: u32 = connection.query_row(
            "SELECT count(*) FROM sqlite_schema WHERE type = 'table' AND name IN ('accounts', 'gacha_pulls', 'launcher_paths')",
            [], |row| row.get(0),
        ).unwrap();
        assert_eq!(tables, 0);
        drop(connection);
        seed_legacy(directory.path());
        assert!(open(directory.path()).is_ok());
    }
}
