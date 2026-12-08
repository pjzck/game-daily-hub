use super::{Archive, FiveStarHit, Game, Imported, Page, PoolSummary, Pull, Summary};
use rusqlite::{
    Connection, OptionalExtension, Row, ToSql, Transaction, TransactionBehavior, params,
};
use std::{
    collections::{BTreeMap, HashMap},
    path::Path,
};

pub(crate) fn import_legacy(transaction: &Transaction<'_>, directory: &Path) -> Result<(), String> {
    if let Some(archives) = crate::storage::read_legacy::<Vec<Archive>>(directory, "gacha.json")? {
        insert(transaction, &archives)
            .map_err(|error| format!("无法导入 gacha.json（{error}）。"))?;
    }
    Ok(())
}

pub(super) fn merge(
    connection: &mut Connection,
    archives: &[Archive],
    skipped: usize,
) -> rusqlite::Result<Imported> {
    let transaction = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let (added, duplicates) = insert(&transaction, archives)?;
    let archives = summaries(&transaction)?;
    transaction.commit()?;
    Ok(Imported {
        archives,
        added,
        duplicates,
        skipped,
    })
}

fn insert(transaction: &Transaction<'_>, archives: &[Archive]) -> rusqlite::Result<(usize, usize)> {
    let mut ensure_archive = transaction.prepare(
        "INSERT INTO gacha_archives (game, uid) VALUES (?1, ?2)
         ON CONFLICT(game, uid) DO NOTHING",
    )?;
    let mut archive_id =
        transaction.prepare("SELECT id FROM gacha_archives WHERE game = ?1 AND uid = ?2")?;
    let mut insert_pull = transaction.prepare(
        "INSERT INTO gacha_pulls (archive_id, record_id, pool, name, rank, pulled_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6)
         ON CONFLICT(archive_id, record_id) DO NOTHING",
    )?;
    let mut added = 0;
    let mut duplicates = 0;
    for archive in archives {
        ensure_archive.execute(params![archive.game, archive.uid])?;
        let id: i64 = archive_id.query_row(params![archive.game, archive.uid], |row| row.get(0))?;
        for pull in &archive.pulls {
            let inserted = insert_pull.execute(params![
                id, pull.id, pull.pool, pull.name, pull.rank, pull.time
            ])?;
            added += inserted;
            duplicates += 1 - inserted;
        }
    }
    Ok((added, duplicates))
}

struct PoolAccumulator {
    total: usize,
    five_star: usize,
    four_star: usize,
    known_rank: usize,
    pity_counter: usize,
    pity_sum: usize,
    five_stars: Vec<FiveStarHit>,
}

impl PoolAccumulator {
    fn new() -> Self {
        Self {
            total: 0,
            five_star: 0,
            four_star: 0,
            known_rank: 0,
            pity_counter: 0,
            pity_sum: 0,
            five_stars: Vec::new(),
        }
    }

    fn record(&mut self, name: String, rank: Option<u8>, time: String) {
        self.total += 1;
        self.pity_counter += 1;
        if let Some(rank_val) = rank {
            self.known_rank += 1;
            if rank_val == 4 {
                self.four_star += 1;
            } else if rank_val == 5 {
                self.five_star += 1;
                self.pity_sum += self.pity_counter;
                self.five_stars.push(FiveStarHit {
                    name,
                    pity: self.pity_counter,
                    time,
                });
                self.pity_counter = 0;
            }
        }
    }

    fn finalize(mut self, pool: String) -> PoolSummary {
        self.five_stars.reverse();
        let average_pity = (self.five_star > 0).then(|| self.pity_sum as f64 / self.five_star as f64);
        PoolSummary {
            pool,
            total: self.total,
            five_star: self.five_star,
            four_star: self.four_star,
            known_rank: self.known_rank,
            pity: self.pity_counter,
            average_pity,
            five_stars: self.five_stars,
        }
    }
}

pub(super) fn summaries(connection: &Connection) -> rusqlite::Result<Vec<Summary>> {
    let mut archive_stmt =
        connection.prepare("SELECT id, game, uid FROM gacha_archives ORDER BY id")?;
    let mut archive_rows = archive_stmt.query([])?;
    let mut index_by_id = HashMap::new();
    let mut summaries = Vec::new();
    while let Some(row) = archive_rows.next()? {
        let id: i64 = row.get(0)?;
        let game: Game = row.get(1)?;
        let uid: String = row.get(2)?;
        index_by_id.insert(id, summaries.len());
        summaries.push(Summary {
            game,
            uid,
            total: 0,
            five_star: 0,
            known_rank: 0,
            pools: BTreeMap::new(),
            pool_stats: Vec::new(),
        });
    }

    let mut pull_stmt = connection.prepare(
        "SELECT archive_id, pool, name, rank, pulled_at
         FROM gacha_pulls
         ORDER BY archive_id ASC, pool ASC, pulled_at ASC, length(CAST(record_id AS BLOB)) ASC, record_id ASC",
    )?;
    let mut pull_rows = pull_stmt.query([])?;
    let mut current_key: Option<(i64, String)> = None;
    let mut current_acc = PoolAccumulator::new();

    let flush = |key: Option<(i64, String)>,
                 acc: PoolAccumulator,
                 index_by_id: &HashMap<i64, usize>,
                 summaries: &mut Vec<Summary>| {
        let Some((archive_id, pool)) = key else {
            return;
        };
        let Some(&idx) = index_by_id.get(&archive_id) else {
            return;
        };
        let summary = &mut summaries[idx];
        summary.total += acc.total;
        summary.five_star += acc.five_star;
        summary.known_rank += acc.known_rank;
        summary.pools.insert(pool.clone(), acc.total);
        summary.pool_stats.push(acc.finalize(pool));
    };

    while let Some(row) = pull_rows.next()? {
        let archive_id: i64 = row.get(0)?;
        let pool: String = row.get(1)?;
        let name: String = row.get(2)?;
        let rank: Option<u8> = row.get(3)?;
        let time: String = row.get(4)?;

        if current_key
            .as_ref()
            .is_some_and(|(cur_id, cur_pool)| *cur_id != archive_id || cur_pool != &pool)
        {
            flush(
                current_key.take(),
                std::mem::replace(&mut current_acc, PoolAccumulator::new()),
                &index_by_id,
                &mut summaries,
            );
        }
        if current_key.is_none() {
            current_key = Some((archive_id, pool));
        }
        current_acc.record(name, rank, time);
    }
    flush(current_key, current_acc, &index_by_id, &mut summaries);

    Ok(summaries)
}

pub(super) fn page(
    connection: &mut Connection,
    game: Game,
    uid: &str,
    pool: Option<&str>,
    min_rank: Option<u8>,
    offset: usize,
) -> rusqlite::Result<Page> {
    let transaction = connection.transaction()?;
    let page = query_page(&transaction, game, uid, pool, min_rank, offset)?;
    transaction.commit()?;
    Ok(page)
}

fn query_page(
    connection: &Connection,
    game: Game,
    uid: &str,
    pool: Option<&str>,
    min_rank: Option<u8>,
    offset: usize,
) -> rusqlite::Result<Page> {
    let id: Option<i64> = connection
        .query_row(
            "SELECT id FROM gacha_archives WHERE game = ?1 AND uid = ?2",
            params![game, uid],
            |row| row.get(0),
        )
        .optional()?;
    let Some(id) = id else {
        return Ok(Page {
            rows: Vec::new(),
            total: 0,
        });
    };
    let offset = i64::try_from(offset).unwrap_or(i64::MAX);
    let mut bindings: Vec<(&str, &dyn ToSql)> = vec![(":id", &id)];
    let mut clauses = vec!["archive_id = :id"];
    if let Some(pool) = &pool {
        bindings.push((":pool", pool));
        clauses.push("pool = :pool");
    }
    if let Some(rank) = &min_rank {
        bindings.push((":min_rank", rank));
        clauses.push("rank >= :min_rank");
    }
    let predicate = clauses.join(" AND ");
    let total = connection.query_row(
        &format!("SELECT count(*) FROM gacha_pulls WHERE {predicate}"),
        bindings.as_slice(),
        |row| row_count(row, 0),
    )?;
    bindings.push((":offset", &offset));
    let mut statement = connection.prepare(&format!(
        "SELECT record_id, pool, name, rank, pulled_at FROM gacha_pulls WHERE {predicate}
         ORDER BY pulled_at DESC, length(CAST(record_id AS BLOB)) DESC, record_id DESC
         LIMIT 50 OFFSET :offset",
    ))?;
    let rows = statement
        .query_map(bindings.as_slice(), |row| {
            Ok(Pull {
                id: row.get(0)?,
                pool: row.get(1)?,
                name: row.get(2)?,
                rank: row.get(3)?,
                time: row.get(4)?,
            })
        })?
        .collect::<rusqlite::Result<_>>()?;
    Ok(Page { rows, total })
}

fn row_count(row: &Row<'_>, column: usize) -> rusqlite::Result<usize> {
    let value: i64 = row.get(column)?;
    usize::try_from(value).map_err(|_| rusqlite::Error::IntegralValueOutOfRange(column, value))
}
