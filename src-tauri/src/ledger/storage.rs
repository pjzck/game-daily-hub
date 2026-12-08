use super::Entry;
use rusqlite::{Connection, params};
use uuid::Uuid;

pub(super) fn list(connection: &mut Connection) -> rusqlite::Result<Vec<Entry>> {
    connection
        .prepare(
            "SELECT id, game, date, title, amount_cents, note
         FROM ledger_entries ORDER BY date DESC, rowid DESC",
        )?
        .query_map([], |row| {
            Ok(Entry {
                id: row.get(0)?,
                game: row.get(1)?,
                date: row.get(2)?,
                title: row.get(3)?,
                amount_cents: row.get(4)?,
                note: row.get(5)?,
            })
        })?
        .collect()
}

pub(super) fn save(
    connection: &Connection,
    entry: Entry,
    editing: bool,
) -> rusqlite::Result<Option<Entry>> {
    let sql = if editing {
        "UPDATE ledger_entries SET game = ?2, date = ?3, title = ?4, amount_cents = ?5, note = ?6 WHERE id = ?1"
    } else {
        "INSERT INTO ledger_entries (id, game, date, title, amount_cents, note) VALUES (?1, ?2, ?3, ?4, ?5, ?6)"
    };
    let changed = connection.execute(
        sql,
        params![
            entry.id,
            entry.game,
            entry.date,
            entry.title,
            entry.amount_cents,
            entry.note
        ],
    )?;
    Ok((changed == 1).then_some(entry))
}

pub(super) fn delete(connection: &Connection, id: Uuid) -> rusqlite::Result<()> {
    connection.execute("DELETE FROM ledger_entries WHERE id = ?1", [id])?;
    Ok(())
}
