//! Saves WCAG scan results to a SQLite database, one row per scan in `scans`, with its
//! pages, each page's criteria outcomes, and each finding.
//!
//! The database lives in the app's data folder (next to its settings file), as
//! `scan-results.sqlite`. Any SQLite tool can open it.

use crate::batch::ScanResult;
use crate::checks::{Level, Outcome, Severity, Version};
use crate::scanner::{self, SavedCheck, SavedFinding, SavedPage};
use rusqlite::{Connection, params};
use std::collections::HashMap;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::time::Duration;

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
    elapsed_ms       INTEGER,
    html             BLOB                                  -- the page's HTML, zlib-compressed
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
";

/// Brings a database made by an earlier version up to date.
fn migrate(conn: &Connection) -> rusqlite::Result<()> {
    // Version 2 keeps each page's HTML, so saved scans can be reopened in full.
    let has_html: bool = conn.query_row("SELECT count(*) FROM pragma_table_info('pages') WHERE name = 'html'", [], |r| r.get::<_, i64>(0))? > 0;
    if !has_html {
        conn.execute_batch("ALTER TABLE pages ADD COLUMN html BLOB;")?;
    }
    conn.execute_batch("PRAGMA user_version = 2;")
}

fn compress(text: &str) -> Option<Vec<u8>> {
    let mut enc = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::default());
    enc.write_all(text.as_bytes()).ok()?;
    enc.finish().ok()
}

fn decompress(bytes: &[u8]) -> Option<String> {
    let mut text = String::new();
    flate2::read::ZlibDecoder::new(bytes).read_to_string(&mut text).ok()?;
    Some(text)
}

/// One saved scan, for the history list.
#[derive(Clone, Debug)]
pub struct ScanSummary {
    pub id: i64,
    /// Local time, "YYYY-MM-DD HH:MM".
    pub scanned_at: String,
    /// "page" or "list".
    pub kind: String,
    pub version: String,
    pub level: String,
    pub depth: usize,
    pub pages: usize,
    /// The first page's address and title.
    pub url: String,
    pub title: Option<String>,
    /// Pages by result.
    pub fails: usize,
    pub reviews: usize,
    pub passes: usize,
    pub errors: usize,
}

/// A saved scan, reopened.
pub struct LoadedScan {
    pub summary: ScanSummary,
    pub version: Version,
    pub level: Level,
    pub pages: Vec<LoadedPage>,
}

pub struct LoadedPage {
    pub url: String,
    pub depth: usize,
    /// Index in `pages` of the page this one was found on.
    pub found_on: Option<usize>,
    pub result: ScanResult,
}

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
        conn.execute_batch("PRAGMA foreign_keys = ON;")
            .and_then(|_| conn.execute_batch(SCHEMA))
            .and_then(|_| migrate(&conn))
            .map_err(|e| format!("Could not set up the database: {e}"))?;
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
                    criteria_failed, criteria_review, criteria_passed, errors, warnings, bytes, elapsed_ms, html)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17, ?18)",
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
                            compress(&r.source.text),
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
                            None::<Vec<u8>>,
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

impl Db {
    /// Every saved scan, newest first.
    pub fn list_scans(&self) -> Result<Vec<ScanSummary>, String> {
        self.scans_where("", []).map_err(|e| format!("Could not read the scan database: {e}"))
    }

    fn scans_where<P: rusqlite::Params>(&self, filter: &str, args: P) -> rusqlite::Result<Vec<ScanSummary>> {
        let sql = format!(
            "SELECT s.id, strftime('%Y-%m-%d %H:%M', s.scanned_at, 'localtime'), s.kind, s.wcag_version, s.wcag_level, s.depth,
                    count(p.id),
                    (SELECT url FROM pages WHERE scan_id = s.id ORDER BY position LIMIT 1),
                    (SELECT title FROM pages WHERE scan_id = s.id ORDER BY position LIMIT 1),
                    sum(p.result = 'fails'), sum(p.result = 'needs review'), sum(p.result = 'no failures'), sum(p.result = 'error')
             FROM scans s LEFT JOIN pages p ON p.scan_id = s.id
             {filter}
             GROUP BY s.id ORDER BY s.id DESC"
        );
        let mut stmt = self.conn.prepare(&sql)?;
        let n = |v: Option<i64>| v.unwrap_or(0).max(0) as usize;
        let rows = stmt.query_map(args, |r| {
            Ok(ScanSummary {
                id: r.get(0)?,
                scanned_at: r.get(1)?,
                kind: r.get(2)?,
                version: r.get(3)?,
                level: r.get(4)?,
                depth: r.get::<_, i64>(5)?.max(1) as usize,
                pages: r.get::<_, i64>(6)?.max(0) as usize,
                url: r.get::<_, Option<String>>(7)?.unwrap_or_default(),
                title: r.get(8)?,
                fails: n(r.get(9)?),
                reviews: n(r.get(10)?),
                passes: n(r.get(11)?),
                errors: n(r.get(12)?),
            })
        })?;
        rows.collect()
    }

    /// Deletes a saved scan with its pages, results and saved HTML.
    pub fn delete_scan(&mut self, id: i64) -> Result<(), String> {
        let deleted = (|| -> rusqlite::Result<usize> {
            let tx = self.conn.transaction()?;
            // Pages point at the page they were found on; clear that first so the pages
            // can go in any order.
            tx.execute("UPDATE pages SET found_on_page_id = NULL WHERE scan_id = ?1", [id])?;
            let n = tx.execute("DELETE FROM scans WHERE id = ?1", [id])?;
            tx.commit()?;
            Ok(n)
        })()
        .map_err(|e| format!("Could not delete scan #{id}: {e}"))?;
        if deleted == 0 {
            return Err(format!("Scan #{id} is no longer in the database."));
        }
        Ok(())
    }

    /// Reads a saved scan back, with each page's report rebuilt.
    pub fn load_scan(&self, id: i64) -> Result<LoadedScan, String> {
        self.load(id).map_err(|e| format!("Could not read scan #{id}: {e}"))?.ok_or_else(|| format!("Scan #{id} is no longer in the database."))
    }

    fn load(&self, id: i64) -> rusqlite::Result<Option<LoadedScan>> {
        let Some(summary) = self.scans_where("WHERE s.id = ?1", [id])?.into_iter().next() else { return Ok(None) };
        let version = Version::parse(&summary.version).unwrap_or(Version::V2_1);
        let level = Level::parse(&summary.level).unwrap_or(Level::AA);
        let mut stmt = self.conn.prepare(
            "SELECT id, url, final_url, http_status, title, depth, found_on_page_id, error, bytes, elapsed_ms, html
             FROM pages WHERE scan_id = ?1 ORDER BY position",
        )?;
        struct Row {
            id: i64,
            url: String,
            final_url: Option<String>,
            status: Option<u16>,
            title: Option<String>,
            depth: usize,
            found_on: Option<i64>,
            error: Option<String>,
            bytes: Option<i64>,
            elapsed_ms: Option<i64>,
            html: Option<Vec<u8>>,
        }
        let rows: Vec<Row> = stmt
            .query_map([id], |r| {
                Ok(Row {
                    id: r.get(0)?,
                    url: r.get(1)?,
                    final_url: r.get(2)?,
                    status: r.get(3)?,
                    title: r.get(4)?,
                    depth: r.get::<_, i64>(5)?.max(1) as usize,
                    found_on: r.get(6)?,
                    error: r.get(7)?,
                    bytes: r.get(8)?,
                    elapsed_ms: r.get(9)?,
                    html: r.get(10)?,
                })
            })?
            .collect::<rusqlite::Result<_>>()?;
        let mut checks_stmt = self.conn.prepare("SELECT criterion, title, level FROM criteria WHERE page_id = ?1 ORDER BY rowid")?;
        let mut findings_stmt =
            self.conn.prepare("SELECT criterion, title, severity, message, snippet, element FROM findings WHERE page_id = ?1 ORDER BY id")?;
        let index_of: HashMap<i64, usize> = rows.iter().enumerate().map(|(i, r)| (r.id, i)).collect();
        let mut pages = Vec::with_capacity(rows.len());
        for row in rows {
            let result = match (row.error, row.final_url) {
                (Some(e), _) => Err(e),
                (None, None) => Err("No results were saved for this page.".to_string()),
                (None, Some(final_url)) => {
                    let checks = checks_stmt
                        .query_map([row.id], |r| {
                            Ok(SavedCheck { criterion: r.get(0)?, title: r.get(1)?, level: Level::parse(&r.get::<_, String>(2)?).unwrap_or(Level::A) })
                        })?
                        .collect::<rusqlite::Result<Vec<_>>>()?;
                    let findings = findings_stmt
                        .query_map([row.id], |r| {
                            Ok(SavedFinding {
                                criterion: r.get(0)?,
                                title: r.get(1)?,
                                severity: if r.get::<_, String>(2)? == "error" { Severity::Error } else { Severity::Warning },
                                message: r.get(3)?,
                                snippet: r.get(4)?,
                                element: r.get(5)?,
                            })
                        })?
                        .collect::<rusqlite::Result<Vec<_>>>()?;
                    Ok(scanner::rebuild(SavedPage {
                        final_url,
                        status: row.status,
                        page_title: row.title,
                        version,
                        level,
                        bytes: row.bytes.unwrap_or(0).max(0) as usize,
                        elapsed: Duration::from_millis(row.elapsed_ms.unwrap_or(0).max(0) as u64),
                        html: row.html.as_deref().and_then(decompress),
                        checks,
                        findings,
                    }))
                }
            };
            pages.push(LoadedPage { url: row.url, depth: row.depth, found_on: row.found_on.and_then(|p| index_of.get(&p).copied()), result });
        }
        Ok(Some(LoadedScan { summary, version, level, pages }))
    }
}

/// Opens the database at `path` and reads scan `id`, on the calling thread (for a background
/// thread: rebuilding many pages' reports takes a moment).
pub fn load_scan_at(path: &Path, id: i64) -> Result<LoadedScan, String> {
    Db::open(path)?.load_scan(id)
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

    #[test]
    fn reopens_saved_scans_as_they_were() {
        let dir = std::env::temp_dir().join(format!("adachecker-db-reopen-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let page = dir.join("page.html");
        std::fs::write(&page, "<html><head><title>T</title></head><body><img src=a.png><p><img src=b.png></p><a href='https://x.example/'>x</a></body></html>").unwrap();
        let scanned = crate::scanner::scan(page.to_str().unwrap(), Version::V2_2, Level::AA);
        let failed: ScanResult = Err("Server responded with HTTP 404.".into());
        let path = dir.join(FILE_NAME);
        let mut db = Db::open(&path).unwrap();
        let records = [
            PageRecord { url: "start", result: &scanned, depth: 1, found_on: None },
            PageRecord { url: "missing", result: &failed, depth: 2, found_on: Some(0) },
        ];
        let id = db.save_scan("list", Version::V2_2, Level::AA, 2, &records).unwrap();

        let list = db.list_scans().unwrap();
        assert_eq!(list.len(), 1);
        let s = &list[0];
        assert_eq!((s.id, s.kind.as_str(), s.version.as_str(), s.level.as_str(), s.depth, s.pages), (id, "list", "2.2", "AA", 2, 2));
        assert_eq!((s.fails, s.errors, s.url.as_str(), s.title.as_deref()), (1, 1, "start", Some("T")));

        let loaded = load_scan_at(&path, id).unwrap();
        assert_eq!((loaded.version, loaded.level, loaded.pages.len()), (Version::V2_2, Level::AA, 2));
        assert_eq!(loaded.pages[1].found_on, Some(0));
        assert_eq!(loaded.pages[1].result.as_ref().unwrap_err(), "Server responded with HTTP 404.");
        let (a, b) = (scanned.as_ref().unwrap(), loaded.pages[0].result.as_ref().unwrap());
        assert_eq!(a.source.text, b.source.text, "the page's HTML comes back");
        assert_eq!(a.links.len(), b.links.len());
        assert_eq!(a.results.len(), b.results.len());
        for (x, y) in a.results.iter().zip(&b.results) {
            assert_eq!((x.criterion, x.title, x.level, x.since, x.outcome()), (y.criterion, y.title, y.level, y.since, y.outcome()));
            assert_eq!(x.findings.len(), y.findings.len());
            for (f, g) in x.findings.iter().zip(&y.findings) {
                assert_eq!((&f.message, &f.snippet, f.severity), (&g.message, &g.snippet, g.severity));
                let (l, m) = (f.locator.as_ref().map(|l| (&l.path, &l.source)), g.locator.as_ref().map(|l| (&l.path, &l.source)));
                assert_eq!(l, m, "element locations and source positions come back");
            }
        }
        assert!(load_scan_at(&path, id + 100).is_err());

        // Deleting removes the scan and everything saved with it.
        let other = db.save_scan("page", Version::V2_1, Level::A, 1, &records[..1]).unwrap();
        db.delete_scan(id).unwrap();
        assert!(db.delete_scan(id).is_err(), "already gone");
        let ids: Vec<i64> = db.list_scans().unwrap().iter().map(|s| s.id).collect();
        assert_eq!(ids, [other]);
        let conn = Connection::open(&path).unwrap();
        let q = |sql: &str| -> i64 { conn.query_row(sql, [], |r| r.get(0)).unwrap() };
        assert_eq!(q(&format!("SELECT count(*) FROM pages WHERE scan_id = {id}")), 0);
        assert_eq!(q("SELECT count(*) FROM criteria WHERE page_id NOT IN (SELECT id FROM pages)"), 0);
        assert_eq!(q("SELECT count(*) FROM findings WHERE page_id NOT IN (SELECT id FROM pages)"), 0);
        assert!(load_scan_at(&path, other).is_ok(), "other scans are untouched");
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn upgrades_a_database_from_before_page_html_was_kept() {
        let dir = std::env::temp_dir().join(format!("adachecker-db-old-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join(FILE_NAME);
        {
            // The first version's schema: no html column.
            let conn = Connection::open(&path).unwrap();
            conn.execute_batch(&SCHEMA.replace(",\n    html             BLOB                                  -- the page's HTML, zlib-compressed", "")).unwrap();
            assert_eq!(conn.query_row("SELECT count(*) FROM pragma_table_info('pages') WHERE name = 'html'", [], |r| r.get::<_, i64>(0)).unwrap(), 0);
            conn.execute_batch(
                "INSERT INTO scans (id, kind, wcag_version, wcag_level, depth, page_count) VALUES (1, 'page', '2.1', 'AA', 1, 1);
                 INSERT INTO pages (id, scan_id, position, url, final_url, title, result, criteria_failed) VALUES (1, 1, 1, 'old.example', 'https://old.example/', 'Old', 'fails', 1);
                 INSERT INTO criteria VALUES (1, '1.1.1', 'Non-text Content: images have text alternatives', 'A', 'fail');
                 INSERT INTO findings (page_id, criterion, title, severity, message, snippet, element) VALUES (1, '1.1.1', 'Non-text Content: images have text alternatives', 'error', 'Missing alt', '<img>', 'html > body:nth-of-type(1) > img:nth-of-type(1)');",
            )
            .unwrap();
        }
        let loaded = load_scan_at(&path, 1).unwrap();
        let r = loaded.pages[0].result.as_ref().unwrap();
        assert_eq!(r.outcomes(Outcome::Fail), 1);
        assert_eq!(r.results[0].findings[0].message, "Missing alt");
        assert!(r.source.text.is_empty() && r.results[0].findings[0].locator.is_none(), "no HTML was saved, so no source or locations");
        std::fs::remove_dir_all(&dir).ok();
    }
}
