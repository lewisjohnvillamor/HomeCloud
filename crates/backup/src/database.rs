//! The database, as one compressed text file for each table.
//!
//! This is PostgreSQL's own `COPY` format, read and written through the
//! connection the server has anyway. There is no `pg_dump` whose version
//! has to match, and the tables are made by the same migrations that made
//! the originals, so a backup from an older HomeCloud is loaded into the
//! layout it came from and then brought up to date.

use std::collections::{BTreeMap, BTreeSet};
use std::fs::File;
use std::io::{BufReader, BufWriter, Read, Write};
use std::path::Path;

use flate2::read::GzDecoder;
use flate2::write::GzEncoder;
use flate2::Compression;
use futures::StreamExt;
use serde::{Deserialize, Serialize};
use sqlx::migrate::Migrator;
use sqlx::postgres::PgConnectOptions;
use sqlx::{ConnectOptions, Connection, Executor, PgConnection};

use crate::BackupError;

/// Left out, and empty after a restore: who was signed in, uploads whose
/// half-sent files are not backed up either, and what a scan works out
/// again from the files.
const LEFT_OUT: [&str; 7] = [
    "_sqlx_migrations",
    "sessions",
    "upload_sessions",
    "tv_pairings",
    "item_text",
    "item_objects",
    "server_backup_runs",
];

const LIST: &str = "tables.json";
const CHUNK: usize = 256 * 1024;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Contents {
    /// The last migration the database had.
    pub schema: i64,
    pub tables: Vec<Table>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Table {
    pub name: String,
    pub columns: Vec<String>,
    pub rows: u64,
}

impl Contents {
    pub fn rows(&self) -> u64 {
        self.tables.iter().map(|table| table.rows).sum()
    }

    pub fn read(folder: &Path) -> Result<Self, BackupError> {
        let bytes = std::fs::read(folder.join(LIST)).map_err(BackupError::Destination)?;
        serde_json::from_slice(&bytes)
            .map_err(|_| BackupError::Unusable("The database in this backup is damaged.".into()))
    }
}

fn quoted(name: &str) -> String {
    format!("\"{}\"", name.replace('"', "\"\""))
}

fn copy_statement(table: &Table, direction: &str) -> String {
    let columns: Vec<String> = table.columns.iter().map(|name| quoted(name)).collect();
    format!(
        "COPY {} ({}) {direction}",
        quoted(&table.name),
        columns.join(", ")
    )
}

/// Writes every table to `folder`, all as they were at one moment.
///
/// The transaction stays open while it writes to the backup disk. That is
/// the one exception to keeping them short: it only reads, holds no lock
/// that anyone waits for, and there is no other way to have a file and its
/// album from the same moment.
pub async fn save(options: &PgConnectOptions, folder: &Path) -> Result<Contents, BackupError> {
    // A folder of its own each time, so nothing from an attempt that was
    // interrupted is left among it.
    let _ = tokio::fs::remove_dir_all(folder).await;
    tokio::fs::create_dir_all(folder)
        .await
        .map_err(BackupError::Destination)?;

    let mut connection = options.connect().await?;
    connection
        .execute("BEGIN ISOLATION LEVEL REPEATABLE READ READ ONLY")
        .await?;
    let schema: i64 = sqlx::query_scalar("SELECT max(version) FROM _sqlx_migrations WHERE success")
        .fetch_one(&mut connection)
        .await?;
    let mut contents = Contents {
        schema,
        tables: tables(&mut connection).await?,
    };
    for table in &mut contents.tables {
        table.rows = save_table(&mut connection, table, folder).await?;
    }
    connection.execute("COMMIT").await?;
    connection.close().await?;

    let list = serde_json::to_vec_pretty(&contents)
        .map_err(|error| BackupError::Destination(error.into()))?;
    crate::destination::write_whole(&folder.join(LIST), &list).map_err(BackupError::Destination)?;
    Ok(contents)
}

async fn tables(connection: &mut PgConnection) -> Result<Vec<Table>, BackupError> {
    let columns: Vec<(String, String)> = sqlx::query_as(
        "SELECT c.relname::text, a.attname::text
         FROM pg_class c
         JOIN pg_attribute a ON a.attrelid = c.oid
         WHERE c.relnamespace = 'public'::regnamespace
           AND c.relkind = 'r'
           AND a.attnum > 0
           AND NOT a.attisdropped
           AND a.attgenerated = ''
         ORDER BY c.relname, a.attnum",
    )
    .fetch_all(connection)
    .await?;
    let mut tables: Vec<Table> = Vec::new();
    for (table, column) in columns {
        if LEFT_OUT.contains(&table.as_str()) {
            continue;
        }
        match tables.last_mut() {
            Some(last) if last.name == table => last.columns.push(column),
            _ => tables.push(Table {
                name: table,
                columns: vec![column],
                rows: 0,
            }),
        }
    }
    Ok(tables)
}

fn file_of(table: &str) -> String {
    format!("{table}.copy.gz")
}

async fn save_table(
    connection: &mut PgConnection,
    table: &Table,
    folder: &Path,
) -> Result<u64, BackupError> {
    let path = folder.join(file_of(&table.name));
    // Compressing and writing block, so they have a thread of their own.
    let (send, mut receive) = tokio::sync::mpsc::channel::<Vec<u8>>(16);
    let writer = tokio::task::spawn_blocking(move || -> std::io::Result<u64> {
        let file = BufWriter::new(File::create(path)?);
        let mut out = GzEncoder::new(file, Compression::default());
        let mut rows = 0;
        while let Some(bytes) = receive.blocking_recv() {
            // One line to a row: line breaks within are written `\n`.
            rows += bytes.iter().filter(|byte| **byte == b'\n').count() as u64;
            out.write_all(&bytes)?;
        }
        let file = out.finish()?.into_inner().map_err(|e| e.into_error())?;
        file.sync_all()?;
        Ok(rows)
    });
    {
        let mut stream = connection
            .copy_out_raw(&copy_statement(table, "TO STDOUT"))
            .await?;
        while let Some(bytes) = stream.next().await {
            if send.send(bytes?.to_vec()).await.is_err() {
                // The writer gave up; it says why below.
                break;
            }
        }
    }
    drop(send);
    finished(writer.await)?.map_err(BackupError::Destination)
}

fn finished<T>(outcome: Result<T, tokio::task::JoinError>) -> Result<T, BackupError> {
    outcome.map_err(|_| BackupError::Unusable("The backup stopped unexpectedly.".into()))
}

/// Loads a backup's tables into an empty database, and brings that up to
/// date. Fails unless every row arrives.
pub async fn load(
    options: &PgConnectOptions,
    folder: &Path,
    migrator: &'static Migrator,
) -> Result<Contents, BackupError> {
    let contents = Contents::read(folder)?;
    if !migrator.version_exists(contents.schema) {
        return Err(BackupError::Unusable(
            "This backup was made by a newer HomeCloud. Update this server first.".into(),
        ));
    }
    let as_it_was = Migrator {
        migrations: migrator
            .iter()
            .filter(|one| one.version <= contents.schema)
            .cloned()
            .collect(),
        ..Migrator::DEFAULT
    };
    let mut connection = options.connect().await?;
    as_it_was
        .run_direct(&mut connection)
        .await
        .map_err(|error| BackupError::Database(error.into()))?;

    // What is in the backup has to be what the migrations made.
    let mut known = BTreeMap::new();
    for table in tables(&mut connection).await? {
        known.insert(table.name, table.columns);
    }
    for table in &contents.tables {
        let columns = known.get(&table.name);
        if !columns.is_some_and(|known| table.columns.iter().all(|one| known.contains(one))) {
            return Err(BackupError::Unusable(format!(
                "The backup has a table this server does not know: {}.",
                table.name
            )));
        }
    }

    let mut transaction = connection.begin().await?;
    // Rows the migrations themselves put in.
    let all: Vec<String> = contents
        .tables
        .iter()
        .map(|one| quoted(&one.name))
        .collect();
    if !all.is_empty() {
        transaction
            .execute(format!("TRUNCATE {} CASCADE", all.join(", ")).as_str())
            .await?;
    }
    for table in in_order(&mut transaction, &contents.tables).await? {
        let rows = load_table(&mut transaction, table, folder).await?;
        if rows != table.rows {
            return Err(BackupError::Unusable(format!(
                "The table {} came back with {rows} rows, not {}.",
                table.name, table.rows
            )));
        }
    }
    transaction.commit().await?;

    migrator
        .run_direct(&mut connection)
        .await
        .map_err(|error| BackupError::Database(error.into()))?;
    connection.execute("ANALYZE").await?;
    connection.close().await?;
    Ok(contents)
}

/// Tables that others refer to first.
async fn in_order<'a>(
    connection: &mut PgConnection,
    tables: &'a [Table],
) -> Result<Vec<&'a Table>, BackupError> {
    let references: Vec<(String, String)> = sqlx::query_as(
        "SELECT a.relname::text, b.relname::text
         FROM pg_constraint c
         JOIN pg_class a ON a.oid = c.conrelid
         JOIN pg_class b ON b.oid = c.confrelid
         WHERE c.contype = 'f'
           AND a.oid <> b.oid
           AND a.relnamespace = 'public'::regnamespace",
    )
    .fetch_all(connection)
    .await?;
    let mut left: Vec<&Table> = tables.iter().collect();
    let mut ordered = Vec::new();
    while !left.is_empty() {
        let waiting: BTreeSet<&str> = left.iter().map(|table| table.name.as_str()).collect();
        let (now, later): (Vec<&Table>, Vec<&Table>) = left.iter().partition(|table| {
            !references
                .iter()
                .any(|(from, to)| *from == table.name && waiting.contains(to.as_str()))
        });
        if now.is_empty() {
            return Err(BackupError::Unusable(
                "The tables refer to each other in a circle.".into(),
            ));
        }
        ordered.extend(now);
        left = later;
    }
    Ok(ordered)
}

async fn load_table(
    connection: &mut PgConnection,
    table: &Table,
    folder: &Path,
) -> Result<u64, BackupError> {
    let path = folder.join(file_of(&table.name));
    let (send, mut receive) = tokio::sync::mpsc::channel::<std::io::Result<Vec<u8>>>(16);
    let reader = tokio::task::spawn_blocking(move || {
        let read = || -> std::io::Result<()> {
            let mut file = GzDecoder::new(BufReader::new(File::open(path)?));
            loop {
                let mut chunk = vec![0; CHUNK];
                let read = file.read(&mut chunk)?;
                if read == 0 {
                    return Ok(());
                }
                chunk.truncate(read);
                if send.blocking_send(Ok(chunk)).is_err() {
                    return Ok(());
                }
            }
        };
        if let Err(error) = read() {
            let _ = send.blocking_send(Err(error));
        }
    });
    let mut copy = connection
        .copy_in_raw(&copy_statement(table, "FROM STDIN"))
        .await?;
    while let Some(chunk) = receive.recv().await {
        match chunk {
            Ok(chunk) => {
                copy.send(chunk).await?;
            }
            Err(error) => {
                copy.abort("the backup could not be read").await?;
                return Err(BackupError::Destination(error));
            }
        }
    }
    let rows = copy.finish().await?;
    finished(reader.await)?;
    Ok(rows)
}

/// Restores into a database made for it and thrown away again, which is
/// the only way to know that a restore would work.
pub async fn try_out(
    options: &PgConnectOptions,
    folder: &Path,
    migrator: &'static Migrator,
) -> Result<Contents, BackupError> {
    // Named after the real one, so what a crash leaves is removed by the
    // next check and never mistaken for anything else's.
    let name = format!(
        "{}_restore_check",
        options.get_database().unwrap_or("homecloud")
    );
    let remove = format!("DROP DATABASE IF EXISTS {} WITH (FORCE)", quoted(&name));
    let mut connection = options.connect().await?;
    connection.execute(remove.as_str()).await?;
    connection
        .execute(format!("CREATE DATABASE {} TEMPLATE template0", quoted(&name)).as_str())
        .await?;
    let outcome = load(&options.clone().database(&name), folder, migrator).await;
    connection.execute(remove.as_str()).await?;
    connection.close().await?;
    outcome
}

/// Empties a database that nobody has begun to use, for a restore.
///
/// A server that was started once has made its tables already. Refuses if
/// there is an account, if anything else is connected, or if the tables
/// are somebody else's.
pub async fn clear_unused(options: &PgConnectOptions) -> Result<(), BackupError> {
    let mut connection = options.connect().await?;
    let others: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM pg_stat_activity
         WHERE datname = current_database() AND pid <> pg_backend_pid()
           AND backend_type = 'client backend'",
    )
    .fetch_one(&mut connection)
    .await?;
    if others > 0 {
        return Err(BackupError::Unusable(
            "Something is still using the database. Stop HomeCloud first: docker compose stop api"
                .into(),
        ));
    }
    let (tables, ours): (i64, bool) = sqlx::query_as(
        "SELECT (SELECT count(*) FROM pg_tables WHERE schemaname = 'public'),
                to_regclass('public._sqlx_migrations') IS NOT NULL
                AND to_regclass('public.users') IS NOT NULL",
    )
    .fetch_one(&mut connection)
    .await?;
    if tables == 0 {
        return Ok(());
    }
    if !ours {
        return Err(BackupError::Unusable(
            "The database holds something that is not HomeCloud's.".into(),
        ));
    }
    let used: bool = sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM users)")
        .fetch_one(&mut connection)
        .await?;
    if used {
        return Err(BackupError::Unusable(
            "This HomeCloud already has accounts. A restore only goes into a new one, so that it \
             can never replace anything."
                .into(),
        ));
    }
    connection
        .execute("DROP SCHEMA public CASCADE; CREATE SCHEMA public")
        .await?;
    connection.close().await?;
    Ok(())
}
