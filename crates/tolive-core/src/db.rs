//! SQLite 库(PRD §10.1):媒体与 Cliplet 持久化,`~/.tolive/library.db`。
//!
//! M2.5 口径(dev-decisions D14):
//! - 增量扫描按 path + size + mtime 判变,命中即复用(不再 ffprobe);
//! - codec/width/fps/has_gps/device_model 列已建,值随 M2.6 的 mp4 box 解析回填;
//! - 缩略缓存键 = fnv1a(path|size|mtime) → `~/.tolive/thumbs/<key>/`。

use std::path::PathBuf;

use rusqlite::Connection;
use serde::Serialize;

pub struct Library {
    conn: Connection,
}

/// 媒体记录(库内一行)
#[derive(Serialize, Clone, Default)]
#[serde(rename_all = "camelCase")]
pub struct MediaRecord {
    pub id: i64,
    pub path: String,
    pub dir_hash: String,
    pub size: i64,
    pub mtime: i64,
    pub filename: String,
    pub duration: f64,
    pub lrf_path: Option<String>,
    pub thumb_dir: Option<String>,
    pub scan_state: i64,
}

/// 导出记录(「导出记录」页数据)
#[derive(Serialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct ExportRow {
    pub id: i64,
    pub media_filename: String,
    pub center_t: f64,
    pub window_w: f64,
    pub export_path: String,
    pub created_at: i64,
}

const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS media (
  id            INTEGER PRIMARY KEY,
  path          TEXT NOT NULL UNIQUE,
  dir_hash      TEXT NOT NULL,
  size          INTEGER NOT NULL,
  mtime         INTEGER NOT NULL,
  sha256        TEXT,
  filename      TEXT NOT NULL,
  device_model  TEXT,
  codec         TEXT,
  pix_fmt       TEXT,
  width         INTEGER,
  height        INTEGER,
  fps           REAL,
  duration      REAL NOT NULL DEFAULT 0,
  bit_rate      INTEGER,
  has_gps       INTEGER DEFAULT 0,
  taken_at      INTEGER,
  lrf_path      TEXT,
  thumb_dir     TEXT,
  scan_state    INTEGER DEFAULT 2,
  created_at    INTEGER NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_media_dir ON media(dir_hash, scan_state);

CREATE TABLE IF NOT EXISTS cliplet (
  id            INTEGER PRIMARY KEY,
  media_id      INTEGER NOT NULL REFERENCES media(id) ON DELETE CASCADE,
  mode          INTEGER NOT NULL DEFAULT 0,
  center_t      REAL NOT NULL,
  start_t       REAL NOT NULL,
  end_t         REAL NOT NULL,
  window_w      REAL NOT NULL DEFAULT 3.0,
  cover_from    TEXT DEFAULT 'center',
  flags         INTEGER DEFAULT 0,
  export_state  INTEGER DEFAULT 0,
  export_path   TEXT,
  created_at    INTEGER NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_cliplet_media ON cliplet(media_id);
";

/// ToLive 数据目录:`~/.tolive/`
pub fn tolive_home() -> PathBuf {
    let home = std::env::var("USERPROFILE")
        .or_else(|_| std::env::var("HOME"))
        .unwrap_or_else(|_| ".".into());
    PathBuf::from(home).join(".tolive")
}

/// fnv1a 64bit 十六进制(目录标识 / 缩略缓存键)
pub fn fnv1a_hex(s: &str) -> String {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in s.as_bytes() {
        h ^= u64::from(*b);
        h = h.wrapping_mul(0x0000_0100_0000_01b3);
    }
    format!("{h:016x}")
}

impl Library {
    pub fn open() -> Result<Self, String> {
        let dir = tolive_home();
        std::fs::create_dir_all(&dir).map_err(|e| format!("建数据目录失败:{e}"))?;
        let conn = Connection::open(dir.join("library.db"))
            .map_err(|e| format!("打开 library.db 失败:{e}"))?;
        conn.pragma_update(None, "journal_mode", "WAL")
            .map_err(|e| format!("设 WAL 失败:{e}"))?;
        conn.execute_batch(SCHEMA).map_err(|e| format!("建表失败:{e}"))?;
        Ok(Self { conn })
    }

    pub fn find_media(&self, path: &str) -> Result<Option<MediaRecord>, String> {
        let mut stmt = self
            .conn
            .prepare("SELECT id, path, dir_hash, size, mtime, filename, duration, lrf_path, thumb_dir, scan_state FROM media WHERE path = ?1")
            .map_err(|e| e.to_string())?;
        let mut rows = stmt
            .query([path])
            .map_err(|e| e.to_string())?;
        if let Some(r) = rows.next().map_err(|e| e.to_string())? {
            let rec = MediaRecord {
                id: r.get(0).map_err(|e| e.to_string())?,
                path: r.get(1).map_err(|e| e.to_string())?,
                dir_hash: r.get(2).map_err(|e| e.to_string())?,
                size: r.get(3).map_err(|e| e.to_string())?,
                mtime: r.get(4).map_err(|e| e.to_string())?,
                filename: r.get(5).map_err(|e| e.to_string())?,
                duration: r.get(6).map_err(|e| e.to_string())?,
                lrf_path: r.get(7).map_err(|e| e.to_string())?,
                thumb_dir: r.get(8).map_err(|e| e.to_string())?,
                scan_state: r.get(9).map_err(|e| e.to_string())?,
            };
            Ok(Some(rec))
        } else {
            Ok(None)
        }
    }

    /// 插入或更新(以 path 为键);返回 id
    pub fn upsert_media(&self, m: &MediaRecord) -> Result<i64, String> {
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs() as i64;
        self.conn
            .query_row(
                "INSERT INTO media (path, dir_hash, size, mtime, filename, duration, lrf_path, thumb_dir, scan_state, created_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)
                 ON CONFLICT(path) DO UPDATE SET
                   dir_hash = excluded.dir_hash,
                   size = excluded.size,
                   mtime = excluded.mtime,
                   filename = excluded.filename,
                   duration = excluded.duration,
                   lrf_path = excluded.lrf_path,
                   scan_state = excluded.scan_state
                 RETURNING id",
                rusqlite::params![
                    m.path,
                    m.dir_hash,
                    m.size,
                    m.mtime,
                    m.filename,
                    m.duration,
                    m.lrf_path,
                    m.thumb_dir,
                    m.scan_state,
                    now
                ],
                |r| r.get(0),
            )
            .map_err(|e| format!("upsert media 失败:{e}"))
    }

    pub fn set_thumb_dir(&self, id: i64, thumb_dir: &str) -> Result<(), String> {
        self.conn
            .execute("UPDATE media SET thumb_dir = ?2 WHERE id = ?1", rusqlite::params![id, thumb_dir])
            .map_err(|e| e.to_string())?;
        Ok(())
    }

    /// 导出落库(mode:0 快速 / 1 精选),返回 cliplet 行 id(D39 自动发送按 id 回查)
    #[allow(clippy::too_many_arguments)]
    pub fn record_export(
        &self,
        media_id: i64,
        mode: i64,
        center_t: f64,
        start_t: f64,
        end_t: f64,
        window_w: f64,
        export_path: &str,
    ) -> Result<i64, String> {
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs() as i64;
        self.conn
            .execute(
                "INSERT INTO cliplet (media_id, mode, center_t, start_t, end_t, window_w, cover_from, export_state, export_path, created_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, 'center', 1, ?7, ?8)",
                rusqlite::params![media_id, mode, center_t, start_t, end_t, window_w, export_path, now],
            )
            .map_err(|e| format!("记录导出失败:{e}"))?;
        Ok(self.conn.last_insert_rowid())
    }

    pub fn recent_exports(&self, limit: i64) -> Result<Vec<ExportRow>, String> {
        let mut stmt = self
            .conn
            .prepare(
                "SELECT c.id, m.filename, c.center_t, c.window_w, c.export_path, c.created_at
                 FROM cliplet c JOIN media m ON m.id = c.media_id
                 WHERE c.export_state = 1
                 ORDER BY c.id DESC LIMIT ?1",
            )
            .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map([limit], |r| {
                Ok(ExportRow {
                    id: r.get(0)?,
                    media_filename: r.get(1)?,
                    center_t: r.get(2)?,
                    window_w: r.get(3)?,
                    export_path: r.get(4)?,
                    created_at: r.get(5)?,
                })
            })
            .map_err(|e| e.to_string())?;
        rows.collect::<Result<Vec<_>, _>>().map_err(|e| e.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fnv1a_is_stable() {
        assert_eq!(fnv1a_hex(""), "cbf29ce484222325");
        assert_eq!(fnv1a_hex("a"), "af63dc4c8601ec8c");
        assert_eq!(fnv1a_hex("a"), fnv1a_hex("a"));
        assert_ne!(fnv1a_hex("a"), fnv1a_hex("b"));
    }
}
