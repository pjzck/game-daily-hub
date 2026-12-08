use crate::storage::Database;
use chrono::NaiveDate;
use serde::{Deserialize, Serialize};
use tauri::State;
use uuid::Uuid;

mod storage;

pub(crate) struct LedgerStore(pub(crate) Database);

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Entry {
    id: Uuid,
    game: String,
    date: String,
    title: String,
    amount_cents: i64,
    note: String,
}

#[derive(Deserialize)]
pub struct EntryInput {
    game: String,
    date: String,
    title: String,
    amount: String,
    note: String,
}

impl EntryInput {
    fn entry(self, id: Uuid) -> Result<Entry, String> {
        let game = self.game.trim();
        let title = self.title.trim();
        let note = self.note.trim();
        if game.is_empty() || game.chars().count() > 80 {
            return Err("请填写 1 至 80 字的游戏名称。".into());
        }
        if title.is_empty() || title.chars().count() > 120 {
            return Err("请填写 1 至 120 字的支出项目。".into());
        }
        if note.chars().count() > 500 {
            return Err("备注最多 500 字。".into());
        }
        if self.date.len() != 10
            || self.date.starts_with("0000")
            || !NaiveDate::parse_from_str(&self.date, "%Y-%m-%d")
                .is_ok_and(|date| date.to_string() == self.date)
        {
            return Err("请选择有效的支出日期。".into());
        }
        Ok(Entry {
            id,
            game: game.to_owned(),
            date: self.date,
            title: title.to_owned(),
            amount_cents: amount_cents(&self.amount)?,
            note: note.to_owned(),
        })
    }
}

fn amount_cents(amount: &str) -> Result<i64, String> {
    let amount = amount.trim();
    let (whole, fraction) = amount.split_once('.').unwrap_or((amount, "0"));
    let digits = |value: &str| !value.is_empty() && value.bytes().all(|byte| byte.is_ascii_digit());
    let invalid = || "请输入大于 0 的人民币金额，最多两位小数。".to_string();
    if !digits(whole) || !digits(fraction) || fraction.len() > 2 {
        return Err(invalid());
    }
    let fraction =
        fraction.parse::<i64>().map_err(|_| invalid())? * if fraction.len() == 1 { 10 } else { 1 };
    let cents = whole
        .parse::<i64>()
        .ok()
        .and_then(|whole| whole.checked_mul(100))
        .and_then(|whole| whole.checked_add(fraction))
        .filter(|&cents| cents <= 9_007_199_254_740_991)
        .ok_or("金额超出可记录范围。")?;
    if cents == 0 {
        return Err(invalid());
    }
    Ok(cents)
}

#[tauri::command]
pub async fn list_ledger_entries(store: State<'_, LedgerStore>) -> Result<Vec<Entry>, String> {
    store.0.run(storage::list).await
}

#[tauri::command]
pub async fn save_ledger_entry(
    id: Option<Uuid>,
    input: EntryInput,
    store: State<'_, LedgerStore>,
) -> Result<Entry, String> {
    let entry = input.entry(id.unwrap_or_else(Uuid::new_v4))?;
    store
        .0
        .run(move |connection| storage::save(connection, entry, id.is_some()))
        .await?
        .ok_or_else(|| "这笔支出已删除，请重新打开记账本。".into())
}

#[tauri::command]
pub async fn delete_ledger_entry(id: Uuid, store: State<'_, LedgerStore>) -> Result<(), String> {
    store
        .0
        .run(move |connection| storage::delete(connection, id))
        .await
}

#[cfg(test)]
mod tests {
    use super::*;

    fn input(date: &str, amount: &str) -> EntryInput {
        EntryInput {
            game: " 明日方舟 ".into(),
            date: date.into(),
            title: "月卡".into(),
            amount: amount.into(),
            note: String::new(),
        }
    }

    #[test]
    fn validates_calendar_dates_and_exact_cents() {
        assert_eq!(amount_cents("0.1").unwrap(), 10);
        assert_eq!(amount_cents("0.02").unwrap(), 2);
        assert_eq!(
            amount_cents("90071992547409.91").unwrap(),
            9_007_199_254_740_991
        );
        for amount in ["0", "-1", "0.001", "1e2", "1.", "90071992547409.92"] {
            assert!(amount_cents(amount).is_err(), "{amount}");
        }
        let id = Uuid::new_v4();
        assert!(input("2024-02-29", "0.10").entry(id).is_ok());
        for date in ["2025-02-29", "2026-11-31", "2026-1-01", "0000-01-01"] {
            assert!(input(date, "0.10").entry(id).is_err(), "{date}");
        }
    }

    #[test]
    fn saves_edits_and_deletes_entries_across_reopen() {
        tauri::async_runtime::block_on(async {
            let directory = tempfile::tempdir().unwrap();
            let id = Uuid::new_v4();
            let database = crate::storage::open(directory.path()).unwrap();
            database
                .run(move |connection| {
                    let entry = input("2026-10-31", "0.10").entry(id).unwrap();
                    assert!(storage::save(connection, entry, false)?.is_some());
                    let edited = input("2026-11-01", "0.12").entry(id).unwrap();
                    assert!(storage::save(connection, edited, true)?.is_some());
                    Ok(())
                })
                .await
                .unwrap();
            drop(database);

            let database = crate::storage::open(directory.path()).unwrap();
            let rows = database.run(storage::list).await.unwrap();
            assert_eq!(rows.len(), 1);
            assert_eq!(rows[0].game, "明日方舟");
            assert_eq!(rows[0].date, "2026-11-01");
            assert_eq!(rows[0].amount_cents, 12);
            database
                .run(move |connection| storage::delete(connection, id))
                .await
                .unwrap();
            assert!(database.run(storage::list).await.unwrap().is_empty());
        });
    }
}
