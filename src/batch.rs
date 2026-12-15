//! WCAG Scanner "List of pages" mode: scans a pasted list of URLs in the background and
//! shows a summary row per page. Any finished page can be opened in the normal one-page view.
//!
//! With a depth above 1 the scan also follows links: depth 2 adds the pages each listed page
//! links to, depth 3 the pages those link to, and so on. Only links to the same site are
//! followed, each page is scanned once, and a run stops adding pages at `MAX_PAGES`.

use crate::checks::{Level, Outcome, Severity, Version};
use crate::links::{self, Parsed};
use crate::scanner::{self, Report};
use eframe::egui::{self, Color32, RichText};
use egui_extras::{Column, TableBuilder};
use std::collections::HashSet;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use url::Url;

/// Pages scanned at once: enough to be quick, few enough not to hammer one site.
pub const WORKERS: usize = 4;

/// The deepest link-following the scanner offers (1 = only the pages given).
pub const MAX_DEPTH: usize = 5;

/// A run stops adding linked pages once it has this many, so a deep scan of a big site
/// can't run away.
pub const MAX_PAGES: usize = 500;

/// One page of a run.
pub struct Row {
    pub url: String,
    pub result: Option<ScanResult>,
    /// 1 for a page that was given; 2 for a page linked from one of those, and so on.
    pub depth: usize,
    /// The row of the page this one was found on.
    pub found_on: Option<usize>,
}

/// Scans pages on worker threads. Unlike `links::start_pool`, pages can be added while it
/// runs, as scanned pages turn up links to follow.
struct Crawl {
    /// Dropped once no page is queued or being scanned, which lets the workers exit.
    jobs: Option<Sender<(usize, String)>>,
    rx: Receiver<(usize, ScanResult)>,
    cancel: Arc<AtomicBool>,
    /// Pages sent to the workers whose results haven't come back.
    in_flight: usize,
}

impl Crawl {
    fn new(version: Version, level: Level, notify: Arc<dyn Fn() + Send + Sync>) -> Crawl {
        let (job_tx, job_rx) = channel::<(usize, String)>();
        let job_rx = Arc::new(Mutex::new(job_rx));
        let (tx, rx) = channel();
        let cancel = Arc::new(AtomicBool::new(false));
        for _ in 0..WORKERS {
            let (job_rx, tx, cancel, notify) = (job_rx.clone(), tx.clone(), cancel.clone(), notify.clone());
            std::thread::spawn(move || {
                loop {
                    let job = job_rx.lock().unwrap_or_else(|e| e.into_inner()).recv();
                    let Ok((i, url)) = job else { break };
                    // Once stopped, queued pages are skipped rather than scanned.
                    if cancel.load(Ordering::Relaxed) {
                        continue;
                    }
                    if tx.send((i, scanner::scan(&url, version, level))).is_err() {
                        break;
                    }
                    notify();
                }
                // Let the UI see the run end.
                drop(tx);
                notify();
            });
        }
        Crawl { jobs: Some(job_tx), rx, cancel, in_flight: 0 }
    }

    fn send(&mut self, i: usize, url: String) {
        if let Some(jobs) = &self.jobs {
            if jobs.send((i, url)).is_ok() {
                self.in_flight += 1;
            }
        }
    }

    fn stop(&mut self) {
        self.cancel.store(true, Ordering::Relaxed);
        self.jobs = None;
    }
}

/// A page address without its `#fragment`, for spotting pages already scanned.
fn page_key(url: &str) -> String {
    match scanner::normalize_url(url) {
        Ok(mut u) => {
            u.set_fragment(None);
            u.to_string()
        }
        Err(_) => url.trim().to_string(),
    }
}

/// The site a page belongs to: its host, ignoring a leading "www.".
fn site_of(url: &str) -> Option<String> {
    let host = Url::parse(url).ok()?.host_str()?.to_ascii_lowercase();
    Some(host.strip_prefix("www.").map(str::to_string).unwrap_or(host))
}

/// False for links that are plainly files rather than web pages (documents, images, media,
/// archives), which aren't worth fetching to find out.
fn looks_like_page(url: &str) -> bool {
    let Ok(u) = Url::parse(url) else { return false };
    let last = u.path().rsplit('/').next().unwrap_or("");
    let Some((_, ext)) = last.rsplit_once('.') else { return true };
    !matches!(
        ext.to_ascii_lowercase().as_str(),
        "pdf" | "doc" | "docx" | "xls" | "xlsx" | "ppt" | "pptx" | "csv" | "txt" | "rtf" | "odt" | "ods" | "odp"
            | "jpg" | "jpeg" | "png" | "gif" | "svg" | "webp" | "bmp" | "ico" | "tif" | "tiff"
            | "mp3" | "mp4" | "m4a" | "m4v" | "mov" | "avi" | "wav" | "webm" | "ogg"
            | "zip" | "gz" | "tar" | "rar" | "7z" | "dmg" | "exe" | "msi" | "pkg"
            | "css" | "js" | "json" | "xml" | "rss" | "ics" | "vcf" | "epub"
    )
}

pub type ScanResult = Result<Report, String>;

/// How a page's scan came out.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PageResult {
    Queued,
    Fails,
    /// No automated failures, but some items need manual review.
    Review,
    Passes,
    /// The page couldn't be fetched or read.
    Error,
}

/// How a scanned page came out, in words (for CSV and the database).
pub fn page_result_text(result: &ScanResult) -> &'static str {
    match scanned_result(result) {
        PageResult::Queued => "not scanned",
        PageResult::Fails => "fails",
        PageResult::Review => "needs review",
        PageResult::Passes => "no failures",
        PageResult::Error => "error",
    }
}

pub fn page_result(row: &Option<ScanResult>) -> PageResult {
    row.as_ref().map_or(PageResult::Queued, scanned_result)
}

fn scanned_result(result: &ScanResult) -> PageResult {
    match result {
        Err(_) => PageResult::Error,
        Ok(r) if r.outcomes(Outcome::Fail) > 0 => PageResult::Fails,
        Ok(r) if r.outcomes(Outcome::Review) > 0 => PageResult::Review,
        Ok(_) => PageResult::Passes,
    }
}

#[derive(Default)]
pub struct BatchScan {
    input: String,
    parsed: Parsed,
    /// The pages of the current/last run, with results as they arrive.
    pub rows: Vec<Row>,
    run: Option<Crawl>,
    /// How deep the current/last run follows links (1 = only the pages given).
    max_depth: usize,
    /// Pages already in `rows`, by `page_key`, including where they redirected to.
    seen: HashSet<String>,
    /// The run reached `MAX_PAGES` and stopped adding linked pages.
    capped: bool,
    /// Set when a run ends, until `take_finished` is called (to save it to the database).
    finished: bool,
    /// What happened when the last run was saved to the database.
    pub saved: Option<Result<i64, String>>,
    /// What happened when a PDF report was last saved.
    pub pdf: Option<Result<std::path::PathBuf, String>>,
    /// Set when the rows were reopened from the scan database: which scan, and when.
    loaded_from: Option<String>,
    started: Option<Instant>,
    took: Option<Duration>,
    stopping: bool,
    /// The WCAG version and level of the current/last run.
    scanned_as: Option<(Version, Level)>,
    only_problems: bool,
    copied: bool,
    autostart: bool,
}

struct Colors {
    fail: Color32,
    review: Color32,
    pass: Color32,
    muted: Color32,
}

fn colors(dark: bool) -> Colors {
    if dark {
        Colors {
            fail: Color32::from_rgb(255, 138, 128),
            review: Color32::from_rgb(255, 204, 102),
            pass: Color32::from_rgb(120, 220, 140),
            muted: Color32::from_rgb(170, 170, 170),
        }
    } else {
        Colors {
            fail: Color32::from_rgb(176, 0, 32),
            review: Color32::from_rgb(138, 76, 0),
            pass: Color32::from_rgb(0, 110, 40),
            muted: Color32::from_rgb(85, 85, 85),
        }
    }
}

/// What the user did in the list view.
pub enum Action {
    /// Start scanning the pasted list.
    Start,
    /// Open page `i`'s full results in the one-page view.
    Open(usize),
    /// Save the results as a PDF report.
    SavePdf,
    /// Open or show a file (the database or a saved PDF).
    File(crate::FileAction),
}

impl BatchScan {
    pub fn is_running(&self) -> bool {
        self.run.is_some()
    }

    /// Replaces the pasted text; optionally starts scanning on the next frame.
    pub fn load(&mut self, text: String, start: bool) {
        self.parsed = links::parse_links(&text);
        self.input = text;
        self.autostart = start;
    }

    /// Shows a saved list run (reopened from the scan database), unless a scan is running.
    pub fn load_saved(&mut self, pages: Vec<crate::db::LoadedPage>, version: Version, level: Level, depth: usize, note: String) {
        if self.is_running() {
            return;
        }
        *self = BatchScan::default();
        self.rows = pages.into_iter().map(|p| Row { url: p.url, result: Some(p.result), depth: p.depth, found_on: p.found_on }).collect();
        // The starting pages go back in the list on the left, ready to scan again.
        self.input = self.rows.iter().filter(|r| r.depth == 1).map(|r| r.url.as_str()).collect::<Vec<_>>().join("\n");
        self.parsed = links::parse_links(&self.input);
        self.scanned_as = Some((version, level));
        self.max_depth = depth.clamp(1, MAX_DEPTH);
        self.loaded_from = Some(note);
    }

    /// Clears the pasted pages and the results, unless a scan is running.
    pub fn reset(&mut self) {
        if !self.is_running() {
            *self = BatchScan::default();
        }
    }

    pub fn take_autostart(&mut self) -> bool {
        std::mem::take(&mut self.autostart)
    }

    /// Scans the pasted pages, following links `depth - 1` levels deep.
    pub fn start(&mut self, version: Version, level: Level, depth: usize, ctx: &egui::Context) {
        let ctx = ctx.clone();
        self.start_run(version, level, depth, Arc::new(move || ctx.request_repaint()));
    }

    fn start_run(&mut self, version: Version, level: Level, depth: usize, notify: Arc<dyn Fn() + Send + Sync>) {
        if self.is_running() || self.parsed.links.is_empty() {
            return;
        }
        let mut run = Crawl::new(version, level, notify);
        self.rows.clear();
        self.seen.clear();
        self.capped = false;
        self.max_depth = depth.clamp(1, MAX_DEPTH);
        for url in self.parsed.links.clone() {
            if self.seen.insert(page_key(&url)) {
                run.send(self.rows.len(), url.clone());
                self.rows.push(Row { url, result: None, depth: 1, found_on: None });
            }
        }
        self.run = Some(run);
        self.started = Some(Instant::now());
        self.took = None;
        self.stopping = false;
        self.scanned_as = Some((version, level));
        self.copied = false;
        self.saved = None;
        self.pdf = None;
    }

    /// Collects finished scans and queues the pages they link to; called every frame
    /// whichever view is shown.
    pub fn poll(&mut self) {
        let Some(run) = &mut self.run else { return };
        let mut arrived = Vec::new();
        let finished = loop {
            match run.rx.try_recv() {
                Ok(x) => arrived.push(x),
                Err(std::sync::mpsc::TryRecvError::Empty) => break false,
                Err(std::sync::mpsc::TryRecvError::Disconnected) => break true,
            }
        };
        run.in_flight -= arrived.len();
        for (i, result) in arrived {
            if let Ok(r) = &result {
                self.seen.insert(page_key(&r.final_url));
            }
            if let Some(row) = self.rows.get_mut(i) {
                row.result = Some(result);
            }
            self.follow_links(i);
        }
        let Some(run) = &mut self.run else { return };
        if run.in_flight == 0 {
            // Nothing left to scan or to find: let the workers finish.
            run.jobs = None;
        }
        if finished {
            self.took = self.started.map(|s| s.elapsed());
            self.run = None;
            self.finished = true;
        }
    }

    /// Queues the same-site pages that page `i` links to, if the run goes that deep.
    fn follow_links(&mut self, i: usize) {
        let Some(row) = self.rows.get(i) else { return };
        if row.depth >= self.max_depth || self.stopping {
            return;
        }
        let Some(Ok(report)) = &row.result else { return };
        let Some(site) = site_of(&report.final_url) else { return };
        let mut found = Vec::new();
        for link in &report.links {
            // `local_anchor` is set for links to this same page.
            if link.local_anchor.is_some() || site_of(&link.url).as_ref() != Some(&site) || !looks_like_page(&link.url) {
                continue;
            }
            let key = page_key(&link.url);
            if self.seen.contains(&key) {
                continue;
            }
            if self.rows.len() + found.len() >= MAX_PAGES {
                self.capped = true;
                break;
            }
            self.seen.insert(key.clone());
            found.push(key);
        }
        let depth = row.depth + 1;
        let Some(run) = &mut self.run else { return };
        for url in found {
            run.send(self.rows.len(), url.clone());
            self.rows.push(Row { url, result: None, depth, found_on: Some(i) });
        }
    }

    fn stop(&mut self) {
        if let Some(run) = &mut self.run {
            run.stop();
            self.stopping = true;
        }
    }

    /// True once after each run ends.
    pub fn take_finished(&mut self) -> bool {
        std::mem::take(&mut self.finished)
    }

    /// The WCAG version, level and depth of the current/last run.
    pub fn scanned_as(&self) -> Option<(Version, Level, usize)> {
        self.scanned_as.map(|(v, l)| (v, l, self.max_depth))
    }

    pub fn report(&self, i: usize) -> Option<&Report> {
        self.rows.get(i).and_then(|r| r.result.as_ref()).and_then(|r| r.as_ref().ok())
    }

    pub fn len(&self) -> usize {
        self.rows.len()
    }

    /// CSV of the results, one line per page.
    pub fn to_csv(&self) -> String {
        let mut out = String::from("url,result,failed_criteria,needs_review,errors,warnings,page_title,final_url,wcag,depth,found_on,error\n");
        for Row { url, result: row, depth, found_on } in &self.rows {
            let found_on = found_on.and_then(|j| self.rows.get(j)).map(|r| links::csv(&r.url)).unwrap_or_default();
            let result = row.as_ref().map_or("not scanned", page_result_text);
            let line = match row {
                Some(Ok(r)) => [
                    links::csv(url),
                    result.into(),
                    r.outcomes(Outcome::Fail).to_string(),
                    r.outcomes(Outcome::Review).to_string(),
                    r.total(Severity::Error).to_string(),
                    r.total(Severity::Warning).to_string(),
                    links::csv(r.page_title.as_deref().unwrap_or("")),
                    links::csv(&r.final_url),
                    format!("{} {}", r.version, r.level),
                    depth.to_string(),
                    found_on,
                    String::new(),
                ]
                .join(","),
                Some(Err(e)) => format!("{},{result},,,,,,,,{depth},{found_on},{}", links::csv(url), links::csv(e)),
                None => format!("{},{result},,,,,,,,{depth},{found_on},", links::csv(url)),
            };
            out.push_str(&line);
            out.push('\n');
        }
        out
    }

    /// The list view: the URL list on the left, results on the right.
    pub fn ui(&mut self, ui: &mut egui::Ui, version: Version, level: Level, depth: usize) -> Option<Action> {
        let mut action = None;
        egui::Panel::left("batch-input")
            .resizable(true)
            .default_size(380.0)
            .min_size(260.0)
            .show(ui, |ui| {
                if self.input_pane(ui, version, level, depth) {
                    action = Some(Action::Start);
                }
            });
        egui::CentralPanel::default().show(ui, |ui| {
            if let Some(a) = self.results_pane(ui) {
                action = Some(a);
            }
        });
        action
    }

    /// Returns true if "Scan N pages" was pressed.
    fn input_pane(&mut self, ui: &mut egui::Ui, version: Version, level: Level, depth: usize) -> bool {
        let c = colors(ui.visuals().dark_mode);
        let mut start = false;
        ui.add_space(6.0);
        ui.heading("Pages to scan");
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            let n = self.parsed.links.len();
            let label = if n == 1 { "Scan 1 page".to_string() } else { format!("Scan {n} pages") };
            if ui
                .add_enabled(!self.is_running() && n > 0, crate::icons::button(crate::icons::MAGNIFYING_GLASS, &label).strong())
                .on_hover_text(format!("Scan each page for WCAG {version} Level {level} ({WORKERS} at a time). {}", depth_text(depth)))
                .on_disabled_hover_text(if n == 0 { "Paste some page addresses first" } else { "A scan is already running" })
                .clicked()
            {
                start = true;
            }
            if self.is_running() {
                if ui.add_enabled(!self.stopping, crate::icons::button(crate::icons::STOP, "Stop")).clicked() {
                    self.stop();
                }
                ui.spinner();
            } else if ui.add_enabled(!self.input.is_empty(), crate::icons::button(crate::icons::BROOM, "Clear")).clicked() {
                self.input.clear();
                self.parsed = Parsed::default();
            }
        });
        ui.add_space(4.0);
        let mut summary = match self.parsed.links.len() {
            0 => "No page addresses found yet.".to_string(),
            1 => "1 page".to_string(),
            n => format!("{n} pages"),
        };
        if self.parsed.duplicates > 0 {
            summary.push_str(&format!(" · {} duplicate(s) ignored", self.parsed.duplicates));
        }
        let summary_label = ui.label(RichText::new(summary).small().color(c.muted));
        ui.add_space(4.0);
        egui::ScrollArea::vertical().id_salt("batch-input-scroll").auto_shrink([false, false]).show(ui, |ui| {
            let edit = ui
                .add_sized(
                    ui.available_size(),
                    egui::TextEdit::multiline(&mut self.input)
                        .font(egui::TextStyle::Monospace)
                        .hint_text("Paste page addresses here, one per line.\n\nhttps://example.com/\nexample.org/about\n\nAddresses inside text, Markdown or HTML are found too.\nLines starting with # are ignored.")
                        .desired_width(f32::INFINITY),
                )
                .labelled_by(summary_label.id);
            if edit.changed() {
                self.parsed = links::parse_links(&self.input);
            }
        });
        start
    }

    /// Returns what the user asked for: a page to open, a PDF, or a file to show.
    fn results_pane(&mut self, ui: &mut egui::Ui) -> Option<Action> {
        let c = colors(ui.visuals().dark_mode);
        ui.add_space(6.0);
        ui.heading("Results");
        if self.rows.is_empty() {
            ui.add_space(20.0);
            ui.vertical_centered(|ui| {
                ui.label(RichText::new("No pages scanned yet.").size(16.0));
                ui.label(RichText::new("Paste page addresses on the left and press Scan.").color(c.muted));
            });
            return None;
        }
        if let Some((v, l)) = self.scanned_as {
            ui.label(RichText::new(format!("WCAG {v} Level {l} · {}", depth_text(self.max_depth))).small().color(c.muted));
        }
        if let Some(note) = &self.loaded_from {
            ui.label(RichText::new(format!("Opened from the scan database: {note}")).small().color(c.muted));
        }
        ui.add_space(4.0);

        let results: Vec<PageResult> = self.rows.iter().map(|r| page_result(&r.result)).collect();
        let count = |p: PageResult| results.iter().filter(|r| **r == p).count();
        let total = self.rows.len();
        let done = total - count(PageResult::Queued);
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new(format!("✖ Fails {}", count(PageResult::Fails))).color(c.fail).strong());
            ui.add_space(8.0);
            ui.label(RichText::new(format!("⚠ Needs review {}", count(PageResult::Review))).color(c.review).strong());
            ui.add_space(8.0);
            ui.label(RichText::new(format!("✔ No failures {}", count(PageResult::Passes))).color(c.pass).strong());
            ui.add_space(8.0);
            ui.label(RichText::new(format!("✖ Couldn't scan {}", count(PageResult::Error))).color(c.fail).strong());
        });
        if self.is_running() {
            let text = if self.stopping {
                format!("Stopping… {done} of {total}")
            } else if self.max_depth > 1 {
                format!("{done} of {total} pages scanned (more may be found)")
            } else {
                format!("{done} of {total} pages scanned")
            };
            ui.add(egui::ProgressBar::new(done as f32 / total.max(1) as f32).text(text));
        } else if let Some(t) = self.took {
            let note = if done < total { format!("Stopped after {done} of {total} pages") } else { format!("Scanned {total} page(s)") };
            ui.label(RichText::new(format!("{note} in {:.1}s", t.as_secs_f64())).small().color(c.muted));
        }
        if self.capped {
            ui.label(RichText::new(format!("⚠ Stopped following links at {MAX_PAGES} pages.")).small().color(c.review));
        }
        let mut action = None;
        if let Some(a) = crate::save_notes(ui, &self.saved, &self.pdf, None) {
            action = Some(Action::File(a));
        }
        ui.horizontal(|ui| {
            ui.checkbox(&mut self.only_problems, "Only pages with problems");
            ui.label(RichText::new("Click a page to open its full results.").small().color(c.muted));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui
                    .add_enabled(!self.is_running() && done > 0, crate::icons::button(crate::icons::FILE_PDF, "Save PDF report…"))
                    .on_hover_text("Save a PDF report: a summary of every page, then each page's failures and items to review")
                    .on_disabled_hover_text("Available when the scan has finished")
                    .clicked()
                {
                    action = Some(Action::SavePdf);
                }
                if ui
                    .add(if self.copied { crate::icons::button(crate::icons::CHECK, "Copied") } else { crate::icons::button(crate::icons::COPY, "Copy as CSV") })
                    .on_hover_text("Copy one line per page, for a spreadsheet")
                    .clicked()
                {
                    ui.ctx().copy_text(self.to_csv());
                    self.copied = true;
                }
            });
        });
        ui.add_space(4.0);

        let shown: Vec<usize> = (0..total)
            .filter(|&i| !self.only_problems || matches!(results[i], PageResult::Fails | PageResult::Review | PageResult::Error))
            .collect();
        if shown.is_empty() {
            ui.label(RichText::new("No pages with problems.").color(c.pass));
            return action;
        }

        let mut clicked = None;
        let row_h = ui.text_style_height(&egui::TextStyle::Body) + 8.0;
        // The Depth column only matters when links were followed.
        let deep = self.max_depth > 1;
        let mut table = TableBuilder::new(ui)
            .id_salt("batch-results")
            .striped(true)
            .resizable(true)
            .sense(egui::Sense::click())
            .auto_shrink([false, false])
            .cell_layout(egui::Layout::left_to_right(egui::Align::Center))
            .column(Column::exact(36.0));
        if deep {
            table = table.column(Column::initial(52.0).at_least(44.0));
        }
        table
            .column(Column::initial(130.0).at_least(100.0))
            .column(Column::initial(70.0).at_least(56.0))
            .column(Column::initial(70.0).at_least(56.0))
            .column(Column::initial(70.0).at_least(56.0))
            .column(Column::initial(220.0).at_least(100.0).clip(true))
            .column(Column::remainder().at_least(160.0).clip(true))
            .header(row_h + 2.0, |mut h| {
                let depth_header = deep.then_some(("Depth", "1 = a page you listed; 2 = linked from one of those; and so on"));
                for (title, hover) in [Some(("#", "")), depth_header, Some(("Result", ""))].into_iter().flatten().chain([
                    ("Failed", "WCAG criteria failed"),
                    ("Errors", "Error findings"),
                    ("Warnings", "Warning findings (need review)"),
                    ("Page title", ""),
                    ("Address", ""),
                ]) {
                    h.col(|ui| {
                        let r = ui.strong(title);
                        if !hover.is_empty() {
                            r.on_hover_text(hover);
                        }
                    });
                }
            })
            .body(|body| {
                body.rows(row_h, shown.len(), |mut row| {
                    let i = shown[row.index()];
                    let Row { url, result, depth, found_on } = &self.rows[i];
                    let (tag, color) = match results[i] {
                        PageResult::Queued => (if self.is_running() { "… Scanning" } else { "Not scanned" }, c.muted),
                        PageResult::Fails => ("✖ Fails", c.fail),
                        PageResult::Review => ("⚠ Needs review", c.review),
                        PageResult::Passes => ("✔ No failures", c.pass),
                        PageResult::Error => ("✖ Couldn't scan", c.fail),
                    };
                    row.col(|ui| {
                        ui.add(egui::Label::new(RichText::new((i + 1).to_string()).color(c.muted)).selectable(false));
                    });
                    if deep {
                        row.col(|ui| {
                            ui.add(egui::Label::new(depth.to_string()).selectable(false));
                        });
                    }
                    row.col(|ui| {
                        ui.add(egui::Label::new(RichText::new(tag).color(color).strong()).selectable(false));
                    });
                    let num = |ui: &mut egui::Ui, n: Option<usize>| {
                        let text = n.map(|n| n.to_string()).unwrap_or_default();
                        ui.add(egui::Label::new(text).selectable(false));
                    };
                    let report = result.as_ref().and_then(|r| r.as_ref().ok());
                    row.col(|ui| num(ui, report.map(|r| r.outcomes(Outcome::Fail))));
                    row.col(|ui| num(ui, report.map(|r| r.total(Severity::Error))));
                    row.col(|ui| num(ui, report.map(|r| r.total(Severity::Warning))));
                    row.col(|ui| {
                        match result {
                            Some(Ok(r)) => {
                                let title = r.page_title.as_deref().unwrap_or("(no title)");
                                ui.add(egui::Label::new(title).truncate().selectable(false)).on_hover_text(title);
                            }
                            Some(Err(e)) => {
                                ui.add(egui::Label::new(RichText::new(e).color(c.fail)).truncate().selectable(false)).on_hover_text(e);
                            }
                            None => {}
                        };
                    });
                    row.col(|ui| {
                        let hover = match found_on.and_then(|j| self.rows.get(j)) {
                            Some(parent) => format!("{url}\nFound on: {}", parent.url),
                            None => url.clone(),
                        };
                        ui.add(egui::Label::new(RichText::new(url).color(c.muted)).truncate().selectable(false)).on_hover_text(hover);
                    });
                    if row.response().clicked() && report.is_some() {
                        clicked = Some(i);
                    }
                });
            });
        clicked.map(Action::Open).or(action)
    }
}

/// Describes a link-following depth, for hover text and the results header.
pub fn depth_text(depth: usize) -> String {
    match depth {
        0 | 1 => "Depth 1: only these pages".to_string(),
        2 => "Depth 2: also the pages they link to on the same site".to_string(),
        n => format!("Depth {n}: also same-site pages up to {} links away", n - 1),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run_to_end(b: &mut BatchScan) {
        let deadline = Instant::now() + Duration::from_secs(30);
        while b.is_running() && Instant::now() < deadline {
            b.poll();
            std::thread::sleep(Duration::from_millis(20));
        }
        assert!(!b.is_running(), "run did not finish");
    }

    #[test]
    fn scans_a_list_of_local_pages() {
        let dir = std::env::temp_dir().join(format!("adachecker-batch-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let good = dir.join("good.html");
        let bad = dir.join("bad.html");
        std::fs::write(&good, r##"<html lang="en"><head><title>Good</title></head><body><a href="#main">Skip</a><main id="main"><h1>Hi</h1></main></body></html>"##).unwrap();
        std::fs::write(&bad, "<html><body><img src=a.png></body></html>").unwrap();
        // The scanner accepts local files too.
        let urls = [good.display().to_string(), bad.display().to_string(), dir.join("missing.html").display().to_string()];
        let mut b = BatchScan::default();
        b.parsed = Parsed { links: urls.to_vec(), ..Default::default() };
        b.start_run(Version::V2_1, Level::AA, 1, Arc::new(|| {}));
        run_to_end(&mut b);
        std::fs::remove_dir_all(&dir).ok();
        let results: Vec<PageResult> = b.rows.iter().map(|r| page_result(&r.result)).collect();
        assert!(matches!(results[0], PageResult::Passes | PageResult::Review), "good page has no failures: {:?}", results[0]);
        assert_eq!(results[1], PageResult::Fails);
        assert_eq!(results[2], PageResult::Error, "a page that can't be read is reported, not dropped");
        assert_eq!(b.report(0).and_then(|r| r.page_title.clone()).as_deref(), Some("Good"));
        assert!(b.report(2).is_none());
        let csv = b.to_csv();
        assert_eq!(csv.lines().count(), 4);
        assert!(csv.lines().nth(2).unwrap().contains(",fails,"), "{csv}");
        assert!(csv.lines().nth(3).unwrap().contains(",error,"), "{csv}");
    }

    /// Serves a few linked pages on localhost: / → a, b; a → c, b, and an off-site page and a PDF.
    fn serve_site() -> String {
        use std::io::{Read, Write};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(mut stream) = stream else { continue };
                let mut buf = [0u8; 4096];
                let n = stream.read(&mut buf).unwrap_or(0);
                let req = String::from_utf8_lossy(&buf[..n]);
                let path = req.split_whitespace().nth(1).unwrap_or("/").to_string();
                let body = match path.as_str() {
                    "/" => r#"<a href="/a">A</a> <a href="/b#part">B</a> <a href="/">Home</a>"#,
                    "/a" => r#"<a href="/c">C</a> <a href="/b">B</a> <a href="https://other.example/">Off</a> <a href="/file.pdf">PDF</a>"#,
                    "/b" | "/c" => "<p>Leaf</p>",
                    _ => "",
                };
                let page = format!("<html lang=en><head><title>{path}</title></head><body>{body}</body></html>");
                let _ = write!(stream, "HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{page}", page.len());
            }
        });
        base
    }

    fn crawl(base: &str, depth: usize) -> Vec<(String, usize)> {
        let mut b = BatchScan::default();
        b.parsed = Parsed { links: vec![format!("{base}/")], ..Default::default() };
        b.start_run(Version::V2_1, Level::AA, depth, Arc::new(|| {}));
        run_to_end(&mut b);
        assert!(b.rows.iter().all(|r| page_result(&r.result) != PageResult::Error), "all pages load");
        let mut got: Vec<(String, usize)> = b.rows.iter().map(|r| (r.url.trim_start_matches(base).to_string(), r.depth)).collect();
        got.sort();
        got
    }

    #[test]
    fn follows_same_site_links_to_the_chosen_depth() {
        let base = serve_site();
        assert_eq!(crawl(&base, 1), [("/".to_string(), 1)]);
        assert_eq!(crawl(&base, 2), [("/".to_string(), 1), ("/a".to_string(), 2), ("/b".to_string(), 2)], "fragments ignored, no repeats");
        assert_eq!(
            crawl(&base, 3),
            [("/".to_string(), 1), ("/a".to_string(), 2), ("/b".to_string(), 2), ("/c".to_string(), 3)],
            "off-site pages and files are not followed"
        );
    }

    #[test]
    fn link_filters() {
        assert_eq!(site_of("https://www.Example.com/x"), site_of("http://example.com/"));
        assert!(looks_like_page("https://e.com/about") && looks_like_page("https://e.com/page.html") && looks_like_page("https://e.com/x.php?y=1"));
        assert!(!looks_like_page("https://e.com/report.PDF") && !looks_like_page("https://e.com/img/logo.png"));
        assert_eq!(page_key("https://e.com/a#top"), page_key("https://e.com/a"));
    }
}
