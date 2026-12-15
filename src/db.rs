//! Saves WCAG scan results to a SQLite database, one row per scan in `scans`, with its
//! pages, each page's criteria outcomes, and each finding.
//!
//! The database lives in the app's data folder (next to its settings file), as
//! `scan-results.sqlite`. Any SQLite tool can open it.

use crate::batch::ScanResult;
use crate::checks::{Level, Outcome, Severity, Version};
use rusqlite::{Connection, params};
use std::collections::HashMap;
use std::path::{Path, PathBuf};

/// Debug builds keep their own database, so testing never mixes with real scan history.
pub const FILE_NAME: &str = if cfg!(debug_assertions) { "scan-results.debug.sqlite" } else { "scan-results.sqlite" };

const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS scans (
    id           INTEGER PRIMARY KEY,
    scanned_at   TEXT NOT NULL DEFAULT (datetime('now')),  -- UTC, 'YYYY-MM-DD HH:MM:SS'
    kind         TEXT NOT NULL,                            -- 'page' or 'list'
    wcag_version TEXT NOT NULL,                            -- '2.0', '2.1', '2.2'
    wcag_level   TEXT NOT NULL,                            -- 'A', 'AA', 'AAA'
    depth        INTEGER NOT NULL DEFAULT 1,               -- how many links deep the scan went
    page_count   INTEGER NOT NULL
);
CREATE TABLE IF NOT EXISTS pages (
    id               INTEGER PRIMARY KEY,
    scan_id          INTEGER NOT NULL REFERENCES scans(id) ON DELETE CASCADE,
    position         INTEGER NOT NULL,                     -- 1-based order within the scan
    url              TEXT NOT NULL,                        -- as given or found
    final_url        TEXT,                                 -- after redirects
    http_status      INTEGER,
    title            TEXT,
    depth            INTEGER NOT NULL DEFAULT 1,
    found_on_page_id INTEGER REFERENCES pages(id),
    result           TEXT NOT NULL,                        -- 'fails', 'needs review', 'no failures', 'error'
    error            TEXT,                                 -- why the page couldn't be scanned
    criteria_failed  INTEGER,
    criteria_review  INTEGER,
    criteria_passed  INTEGER,
    errors           INTEGER,
    warnings         INTEGER,
    bytes            INTEGER,
    elapsed_ms       INTEGER
);
-- One row per check run on a page. A few criteria (1.3.1, 4.1.2) have more than one check.
CREATE TABLE IF NOT EXISTS criteria (
    page_id   INTEGER NOT NULL REFERENCES pages(id) ON DELETE CASCADE,
    criterion TEXT NOT NULL,                               -- e.g. '1.1.1'
    title     TEXT NOT NULL,                               -- the check's title
    level     TEXT NOT NULL,
    outcome   TEXT NOT NULL,                               -- 'fail', 'review', 'pass'
    PRIMARY KEY (page_id, criterion, title)
);
CREATE TABLE IF NOT EXISTS findings (
    id        INTEGER PRIMARY KEY,
    page_id   INTEGER NOT NULL REFERENCES pages(id) ON DELETE CASCADE,
    criterion TEXT NOT NULL,
    title     TEXT NOT NULL,                               -- the check's title, as in criteria
    severity  TEXT NOT NULL,                               -- 'error' or 'warning'
    message   TEXT NOT NULL,
    snippet   TEXT,                                        -- the offending HTML
    element   TEXT                                         -- CSS path to the element
);
CREATE INDEX IF NOT EXISTS pages_by_scan ON pages(scan_id);
CREATE INDEX IF NOT EXISTS findings_by_page ON findings(page_id);
PRAGMA user_version = 1;
";

/// One scanned page to save.
pub struct PageRecord<'a> {
    pub url: &'a str,
    pub result: &'a ScanResult,
    pub depth: usize,
    /// Index, within the records being saved, of the page this one was found on.
    pub found_on: Option<usize>,
}

/// Where the app keeps its scan database.
pub fn default_path() -> Option<PathBuf> {
    eframe::storage_dir("ADA Checker").map(|d| d.join(FILE_NAME))
}

pub struct Db {
    conn: Connection,
}

impl Db {
    /// Opens (creating if needed) the database in the app's data folder.
    pub fn open_default() -> Result<Db, String> {
        let path = default_path().ok_or("No folder for app data was found.")?;
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir).map_err(|e| format!("Could not create {}: {e}", dir.display()))?;
        }
        Db::open(&path)
    }

    pub fn open(path: &Path) -> Result<Db, String> {
        let conn = Connection::open(path).map_err(|e| format!("Could not open {}: {e}", path.display()))?;
        conn.execute_batch("PRAGMA foreign_keys = ON;").and_then(|_| conn.execute_batch(SCHEMA)).map_err(|e| format!("Could not set up the database: {e}"))?;
        Ok(Db { conn })
    }

    /// Saves one scan and returns its id. `kind` is "page" or "list".
    pub fn save_scan(&mut self, kind: &str, version: Version, level: Level, depth: usize, pages: &[PageRecord]) -> Result<i64, String> {
        self.save(kind, version, level, depth, pages).map_err(|e| format!("Could not save the scan: {e}"))
    }

    fn save(&mut self, kind: &str, version: Version, level: Level, depth: usize, pages: &[PageRecord]) -> rusqlite::Result<i64> {
        let tx = self.conn.transaction()?;
        tx.execute(
            "INSERT INTO scans (kind, wcag_version, wcag_level, depth, page_count) VALUES (?1, ?2, ?3, ?4, ?5)",
            params![kind, version.to_string(), level.to_string(), depth as i64, pages.len() as i64],
        )?;
        let scan_id = tx.last_insert_rowid();
        let mut page_ids: HashMap<usize, i64> = HashMap::new();
        {
            let mut insert_page = tx.prepare(
                "INSERT INTO pages (scan_id, position, url, final_url, http_status, title, depth, found_on_page_id, result, error,
                    criteria_failed, criteria_review, criteria_passed, errors, warnings, bytes, elapsed_ms)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17)",
            )?;
            let mut insert_criterion = tx.prepare("INSERT INTO criteria (page_id, criterion, title, level, outcome) VALUES (?1, ?2, ?3, ?4, ?5)")?;
            let mut insert_finding =
                tx.prepare("INSERT INTO findings (page_id, criterion, title, severity, message, snippet, element) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)")?;
            for (i, page) in pages.iter().enumerate() {
                let found_on = page.found_on.and_then(|j| page_ids.get(&j).copied());
                let result = crate::batch::page_result_text(page.result);
                match page.result {
                    Ok(r) => {
                        insert_page.execute(params![
                            scan_id,
                            (i + 1) as i64,
                            page.url,
                            r.final_url,
                            r.status,
                            r.page_title,
                            page.depth as i64,
                            found_on,
                            result,
                            None::<String>,
                            r.outcomes(Outcome::Fail) as i64,
                            r.outcomes(Outcome::Review) as i64,
                            r.outcomes(Outcome::Pass) as i64,
                            r.total(Severity::Error) as i64,
                            r.total(Severity::Warning) as i64,
                            r.bytes as i64,
                            r.elapsed.as_millis() as i64,
                        ])?;
                        let page_id = tx.last_insert_rowid();
                        page_ids.insert(i, page_id);
                        for rule in &r.results {
                            let outcome = match rule.outcome() {
                                Outcome::Fail => "fail",
                                Outcome::Review => "review",
                                Outcome::Pass => "pass",
                            };
                            insert_criterion.execute(params![page_id, rule.criterion, rule.title, rule.level.to_string(), outcome])?;
                            for f in &rule.findings {
                                let severity = match f.severity {
                                    Severity::Error => "error",
                                    Severity::Warning => "warning",
                                };
                                insert_finding.execute(params![page_id, rule.criterion, rule.title, severity, f.message, f.snippet, f.locator.as_ref().map(|l| &l.path)])?;
                            }
                        }
                    }
                    Err(e) => {
                        insert_page.execute(params![
                            scan_id,
                            (i + 1) as i64,
                            page.url,
                            None::<String>,
                            None::<u16>,
                            None::<String>,
                            page.depth as i64,
                            found_on,
                            result,
                            e,
                            None::<i64>,
                            None::<i64>,
                            None::<i64>,
                            None::<i64>,
                            None::<i64>,
                            None::<i64>,
                            None::<i64>,
                        ])?;
                        page_ids.insert(i, tx.last_insert_rowid());
                    }
                }
            }
        }
        tx.commit()?;
        Ok(scan_id)
    }
}

/// The local date and time now, as "YYYY-MM-DD HH:MM", for report headings.
pub fn local_now() -> String {
    Connection::open_in_memory()
        .and_then(|c| c.query_row("SELECT strftime('%Y-%m-%d %H:%M', 'now', 'localtime')", [], |r| r.get(0)))
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn saves_pages_criteria_and_findings() {
        let dir = std::env::temp_dir().join(format!("adachecker-db-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let page = dir.join("page.html");
        std::fs::write(&page, "<html><body><img src=a.png><a href='x.html'>x</a></body></html>").unwrap();
        let scanned = crate::scanner::scan(page.to_str().unwrap(), Version::V2_1, Level::AA);
        let failed: ScanResult = Err("Server responded with HTTP 404.".into());
        let path = dir.join(FILE_NAME);
        let mut db = Db::open(&path).unwrap();
        let records = [
            PageRecord { url: "start", result: &scanned, depth: 1, found_on: None },
            PageRecord { url: "missing", result: &failed, depth: 2, found_on: Some(0) },
        ];
        let id = db.save_scan("list", Version::V2_1, Level::AA, 2, &records).unwrap();
        // Saving again makes a second scan rather than replacing the first.
        assert_eq!(db.save_scan("page", Version::V2_1, Level::AA, 1, &records[..1]).unwrap(), id + 1);
        drop(db);

        let conn = Connection::open(&path).unwrap();
        let q = |sql: &str| -> i64 { conn.query_row(sql, [], |r| r.get(0)).unwrap() };
        assert_eq!(q("SELECT count(*) FROM scans"), 2);
        assert_eq!(q(&format!("SELECT count(*) FROM pages WHERE scan_id = {id}")), 2);
        assert_eq!(q("SELECT count(*) FROM pages WHERE result = 'error' AND error LIKE '%404%' AND found_on_page_id IS NOT NULL"), 1);
        let report = scanned.as_ref().unwrap();
        assert_eq!(q(&format!("SELECT count(*) FROM criteria WHERE page_id = (SELECT min(id) FROM pages)")), report.results.len() as i64);
        assert_eq!(q("SELECT count(*) FROM findings WHERE criterion = '1.1.1' AND severity = 'error' AND snippet LIKE '<img%'"), 2, "once per saved scan");
        assert_eq!(q("SELECT criteria_failed FROM pages WHERE id = 1"), report.outcomes(Outcome::Fail) as i64);
        // Reopening an existing database works and keeps its data.
        assert_eq!(Db::open(&path).unwrap().save_scan("page", Version::V2_2, Level::A, 1, &records[..1]).unwrap(), id + 2);
        std::fs::remove_dir_all(&dir).ok();
        assert_eq!(local_now().len(), 16);
    }
}
