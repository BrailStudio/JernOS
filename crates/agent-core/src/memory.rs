use std::{
    path::Path,
    sync::Mutex,
    time::{SystemTime, UNIX_EPOCH},
};

use rusqlite::{params, Connection};
use serde::Serialize;

use crate::error::Result;

#[derive(Debug, Clone, Serialize)]
pub struct AuditRow {
    pub ts: i64,
    pub tool: String,
    pub args: String,
    pub decision: String,
    pub result: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct NoteRow {
    pub id: i64,
    pub text: String,
    pub ts: i64,
    /// True when this note has a meaning-search vector for the current embedding model.
    pub indexed: bool,
}

/// SQLite: audit log of every tool call, plus notes that can be searched by words (FTS5)
/// and, when embeddings are switched on, by meaning (vectors stored next to the notes).
pub struct Memory {
    conn: Mutex<Connection>,
}

fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

fn clip(s: &str, n: usize) -> String {
    s.chars().take(n).collect()
}

/// Turn free text into a safe FTS5 query: "word1" OR "word2" ...
fn fts_query(q: &str) -> String {
    q.split_whitespace()
        .map(|w| w.chars().filter(|c| c.is_alphanumeric()).collect::<String>())
        .filter(|w| w.chars().count() >= 2)
        .take(8)
        .map(|w| format!("\"{w}\""))
        .collect::<Vec<_>>()
        .join(" OR ")
}

fn to_blob(v: &[f32]) -> Vec<u8> {
    v.iter().flat_map(|f| f.to_le_bytes()).collect()
}

fn from_blob(b: &[u8]) -> Vec<f32> {
    b.chunks_exact(4).map(|c| f32::from_le_bytes([c[0], c[1], c[2], c[3]])).collect()
}

impl Memory {
    pub fn open(path: &Path) -> Result<Self> {
        let conn = Connection::open(path)?;
        conn.execute_batch(
            "PRAGMA journal_mode=WAL;
             PRAGMA synchronous=NORMAL;
             PRAGMA cache_size=-2000;
             CREATE TABLE IF NOT EXISTS audit (
                 id INTEGER PRIMARY KEY,
                 ts INTEGER NOT NULL,
                 tool TEXT NOT NULL,
                 args TEXT NOT NULL,
                 decision TEXT NOT NULL,
                 result TEXT NOT NULL
             );
             CREATE VIRTUAL TABLE IF NOT EXISTS notes USING fts5(text);
             CREATE TABLE IF NOT EXISTS note_meta (
                 note_id INTEGER PRIMARY KEY,
                 ts INTEGER NOT NULL
             );
             CREATE TABLE IF NOT EXISTS note_vecs (
                 note_id INTEGER PRIMARY KEY,
                 model TEXT NOT NULL,
                 vec BLOB NOT NULL
             );",
        )?;
        Ok(Self { conn: Mutex::new(conn) })
    }

    // ------------------------------------------------------------- audit log

    pub fn log(&self, tool: &str, args: &str, decision: &str, result: &str) {
        if let Ok(c) = self.conn.lock() {
            let _ = c.execute(
                "INSERT INTO audit (ts, tool, args, decision, result) VALUES (?1, ?2, ?3, ?4, ?5)",
                params![now(), tool, clip(args, 1000), decision, clip(result, 500)],
            );
        }
    }

    pub fn recent_audit(&self, limit: usize) -> Result<Vec<AuditRow>> {
        let c = self.conn.lock().unwrap();
        let mut stmt = c.prepare(
            "SELECT ts, tool, args, decision, result FROM audit ORDER BY id DESC LIMIT ?1",
        )?;
        let rows: Vec<AuditRow> = stmt
            .query_map(params![limit as i64], |r| {
                Ok(AuditRow {
                    ts: r.get(0)?,
                    tool: r.get(1)?,
                    args: r.get(2)?,
                    decision: r.get(3)?,
                    result: r.get(4)?,
                })
            })?
            .filter_map(|r| r.ok())
            .collect();
        Ok(rows)
    }

    // ----------------------------------------------------------------- notes

    /// Save a note and return its id.
    pub fn add_note(&self, text: &str) -> Result<i64> {
        let c = self.conn.lock().unwrap();
        c.execute("INSERT INTO notes (text) VALUES (?1)", params![clip(text, 2000)])?;
        let id = c.last_insert_rowid();
        c.execute(
            "INSERT OR REPLACE INTO note_meta (note_id, ts) VALUES (?1, ?2)",
            params![id, now()],
        )?;
        Ok(id)
    }

    pub fn remember(&self, text: &str) -> Result<()> {
        self.add_note(text).map(|_| ())
    }

    /// Word search. Returns (id, text), best match first.
    pub fn search_fts(&self, query: &str, limit: usize) -> Result<Vec<(i64, String)>> {
        let q = fts_query(query);
        if q.is_empty() {
            return Ok(vec![]);
        }
        let c = self.conn.lock().unwrap();
        let mut stmt = c.prepare(
            "SELECT rowid, text FROM notes WHERE notes MATCH ?1 ORDER BY rank LIMIT ?2",
        )?;
        let rows: Vec<(i64, String)> = stmt
            .query_map(params![q, limit as i64], |r| Ok((r.get(0)?, r.get(1)?)))?
            .filter_map(|r| r.ok())
            .collect();
        Ok(rows)
    }

    pub fn recall(&self, query: &str, limit: usize) -> Result<Vec<String>> {
        Ok(self.search_fts(query, limit)?.into_iter().map(|(_, t)| t).collect())
    }

    pub fn notes_by_ids(&self, ids: &[i64]) -> Result<Vec<(i64, String)>> {
        let c = self.conn.lock().unwrap();
        let mut out = Vec::new();
        for id in ids {
            if let Ok(t) = c.query_row("SELECT text FROM notes WHERE rowid = ?1", params![id], |r| r.get::<_, String>(0)) {
                out.push((*id, t));
            }
        }
        Ok(out)
    }

    /// Newest notes first, or the words-search results when a query is given.
    pub fn list_notes(&self, query: Option<&str>, limit: usize, vec_key: &str) -> Result<Vec<NoteRow>> {
        let base: Vec<(i64, String)> = match query.map(|q| q.trim()).filter(|q| !q.is_empty()) {
            Some(q) => self.search_fts(q, limit)?,
            None => {
                let c = self.conn.lock().unwrap();
                let mut stmt = c.prepare("SELECT rowid, text FROM notes ORDER BY rowid DESC LIMIT ?1")?;
                let rows: Vec<(i64, String)> = stmt
                    .query_map(params![limit as i64], |r| Ok((r.get(0)?, r.get(1)?)))?
                    .filter_map(|r| r.ok())
                    .collect();
                rows
            }
        };
        let c = self.conn.lock().unwrap();
        let mut out = Vec::new();
        for (id, text) in base {
            let ts: i64 = c
                .query_row("SELECT ts FROM note_meta WHERE note_id = ?1", params![id], |r| r.get(0))
                .unwrap_or(0);
            let indexed: bool = c
                .query_row(
                    "SELECT 1 FROM note_vecs WHERE note_id = ?1 AND model = ?2",
                    params![id, vec_key],
                    |_| Ok(true),
                )
                .unwrap_or(false);
            out.push(NoteRow { id, text, ts, indexed });
        }
        Ok(out)
    }

    pub fn delete_note(&self, id: i64) -> Result<()> {
        let c = self.conn.lock().unwrap();
        c.execute("DELETE FROM notes WHERE rowid = ?1", params![id])?;
        c.execute("DELETE FROM note_meta WHERE note_id = ?1", params![id])?;
        c.execute("DELETE FROM note_vecs WHERE note_id = ?1", params![id])?;
        Ok(())
    }

    // -------------------------------------------------- meaning-search vectors

    pub fn set_vector(&self, id: i64, key: &str, v: &[f32]) -> Result<()> {
        let c = self.conn.lock().unwrap();
        c.execute(
            "INSERT OR REPLACE INTO note_vecs (note_id, model, vec) VALUES (?1, ?2, ?3)",
            params![id, key, to_blob(v)],
        )?;
        Ok(())
    }

    /// Every stored vector made with this embedding model (a few thousand notes at most).
    pub fn all_vectors(&self, key: &str) -> Result<Vec<(i64, Vec<f32>)>> {
        let c = self.conn.lock().unwrap();
        let mut stmt = c.prepare("SELECT note_id, vec FROM note_vecs WHERE model = ?1 LIMIT 20000")?;
        let rows: Vec<(i64, Vec<f32>)> = stmt
            .query_map(params![key], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, Vec<u8>>(1)?)))?
            .filter_map(|r| r.ok())
            .map(|(id, b)| (id, from_blob(&b)))
            .collect();
        Ok(rows)
    }

    /// Notes that have no vector yet for this embedding model.
    pub fn notes_without_vector(&self, key: &str, limit: usize) -> Result<Vec<(i64, String)>> {
        let c = self.conn.lock().unwrap();
        let mut stmt = c.prepare(
            "SELECT n.rowid, n.text FROM notes n
             LEFT JOIN note_vecs v ON v.note_id = n.rowid AND v.model = ?1
             WHERE v.note_id IS NULL LIMIT ?2",
        )?;
        let rows: Vec<(i64, String)> = stmt
            .query_map(params![key, limit as i64], |r| Ok((r.get(0)?, r.get(1)?)))?
            .filter_map(|r| r.ok())
            .collect();
        Ok(rows)
    }

    pub fn count_without_vector(&self, key: &str) -> Result<usize> {
        let c = self.conn.lock().unwrap();
        let n: i64 = c.query_row(
            "SELECT COUNT(*) FROM notes n
             LEFT JOIN note_vecs v ON v.note_id = n.rowid AND v.model = ?1
             WHERE v.note_id IS NULL",
            params![key],
            |r| r.get(0),
        )?;
        Ok(n.max(0) as usize)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_safe_word_queries() {
        assert_eq!(fts_query("my wifi, a code!"), "\"my\" OR \"wifi\" OR \"code\"");
        assert_eq!(fts_query(""), "");
        assert_eq!(fts_query("a b"), "");
        // quotes and operators cannot break the query
        assert_eq!(fts_query("x\" OR 1=1"), "\"OR\" OR \"11\"");
    }

    #[test]
    fn vectors_survive_storage() {
        let v = vec![1.0_f32, -2.5, 0.125];
        assert_eq!(from_blob(&to_blob(&v)), v);
    }

    #[test]
    fn notes_can_be_added_found_and_deleted() {
        let path = std::env::temp_dir().join(format!("jern-test-{}.db", std::process::id()));
        let _ = std::fs::remove_file(&path);
        let mem = Memory::open(&path).unwrap();

        let id = mem.add_note("the router password is in the kitchen drawer").unwrap();
        mem.add_note("buy milk tomorrow").unwrap();

        let hits = mem.search_fts("router password", 5).unwrap();
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].0, id);

        mem.set_vector(id, "local:test", &[0.5, 0.5]).unwrap();
        assert_eq!(mem.all_vectors("local:test").unwrap().len(), 1);
        assert_eq!(mem.count_without_vector("local:test").unwrap(), 1);

        mem.delete_note(id).unwrap();
        assert!(mem.search_fts("router", 5).unwrap().is_empty());
        assert!(mem.all_vectors("local:test").unwrap().is_empty());

        drop(mem);
        let _ = std::fs::remove_file(&path);
    }
}
