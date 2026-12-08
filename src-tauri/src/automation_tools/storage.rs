use super::Tool;
use rusqlite::{Connection, OptionalExtension, Transaction, params};
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
};

crate::storage::sql_text_enum!(Tool {
    Maa => "maa",
    M9a => "m9a",
    Genshin => "genshin",
    Starrail => "starrail",
    Mumu => "mumu",
});

pub(crate) fn import_legacy(transaction: &Transaction<'_>, directory: &Path) -> Result<(), String> {
    if let Some(paths) =
        crate::storage::read_legacy::<BTreeMap<Tool, PathBuf>>(directory, "launchers.json")?
    {
        for (tool, path) in paths {
            set(transaction, tool, Some(&path))
                .map_err(|error| format!("无法导入 launchers.json（{error}）。"))?;
        }
    }
    Ok(())
}

pub(super) fn paths(connection: &Connection) -> rusqlite::Result<BTreeMap<Tool, PathBuf>> {
    connection
        .prepare("SELECT tool, path FROM launcher_paths")?
        .query_map([], |row| {
            Ok((row.get(0)?, PathBuf::from(row.get::<_, String>(1)?)))
        })?
        .collect()
}

pub(super) fn path(connection: &Connection, tool: Tool) -> rusqlite::Result<Option<PathBuf>> {
    connection
        .query_row(
            "SELECT path FROM launcher_paths WHERE tool = ?1",
            [tool],
            |row| row.get::<_, String>(0).map(PathBuf::from),
        )
        .optional()
}

pub(super) fn set(
    connection: &Connection,
    tool: Tool,
    path: Option<&Path>,
) -> rusqlite::Result<()> {
    if let Some(path) = path {
        let path = path
            .to_str()
            .ok_or_else(|| rusqlite::Error::InvalidPath(path.into()))?;
        connection.execute(
            "INSERT INTO launcher_paths (tool, path) VALUES (?1, ?2)
             ON CONFLICT(tool) DO UPDATE SET path = excluded.path",
            params![tool, path],
        )?;
    } else {
        connection.execute("DELETE FROM launcher_paths WHERE tool = ?1", [tool])?;
    }
    Ok(())
}
