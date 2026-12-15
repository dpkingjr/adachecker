//! WCAG Scanner "History": the scans saved in the scan database, newest first. Clicking one
//! reopens it in the one-page or list view.

use crate::db::{self, LoadedScan, ScanSummary};
use eframe::egui::{self, Color32, RichText};
use egui_extras::{Column, TableBuilder};
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, channel};

/// What the user did in the history view.
pub enum Action {
    /// Reopen this scan.
    Open(i64),
    /// Delete this scan (confirmed).
    Delete(i64),
}

pub struct History {
    rows: Vec<ScanSummary>,
    /// The scan whose Delete button was pressed, while its confirmation is shown.
    confirm_delete: Option<ScanSummary>,
    /// What happened at the last delete.
    pub deleted: Option<Result<i64, String>>,
    error: Option<String>,
    filter: String,
    /// Re-read the list from the database before it is next shown.
    pub stale: bool,
    /// The saved scan being opened (read and rebuilt on a background thread).
    opening: Option<(i64, Receiver<Result<LoadedScan, String>>)>,
    open_error: Option<String>,
}

impl Default for History {
    fn default() -> Self {
        History { rows: Vec::new(), confirm_delete: None, deleted: None, error: None, filter: String::new(), stale: true, opening: None, open_error: None }
    }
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

impl History {
    /// Replaces the list with what the database holds now.
    pub fn refresh(&mut self, list: Result<Vec<ScanSummary>, String>) {
        self.stale = false;
        match list {
            Ok(rows) => {
                self.rows = rows;
                self.error = None;
            }
            Err(e) => self.error = Some(e),
        }
    }

    /// Starts reading scan `id` from the database at `path`, in the background.
    pub fn start_open(&mut self, id: i64, path: PathBuf, ctx: &egui::Context) {
        if self.opening.is_some() {
            return;
        }
        let (tx, rx) = channel();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let _ = tx.send(db::load_scan_at(&path, id));
            ctx.request_repaint();
        });
        self.opening = Some((id, rx));
        self.open_error = None;
    }

    /// The opened scan, once it has been read.
    pub fn poll_open(&mut self) -> Option<LoadedScan> {
        let (_, rx) = self.opening.as_ref()?;
        let result = match rx.try_recv() {
            Ok(r) => r,
            Err(std::sync::mpsc::TryRecvError::Empty) => return None,
            Err(std::sync::mpsc::TryRecvError::Disconnected) => Err("Reading the saved scan stopped unexpectedly.".to_string()),
        };
        self.opening = None;
        match result {
            Ok(scan) => Some(scan),
            Err(e) => {
                self.open_error = Some(e);
                None
            }
        }
    }

    fn matches(&self, s: &ScanSummary) -> bool {
        let f = self.filter.trim().to_lowercase();
        f.is_empty()
            || s.url.to_lowercase().contains(&f)
            || s.title.as_deref().is_some_and(|t| t.to_lowercase().contains(&f))
            || s.scanned_at.contains(&f)
    }

    /// Asks before deleting; returns the scan to delete once confirmed.
    fn confirm_ui(&mut self, ctx: &egui::Context) -> Option<i64> {
        let s = self.confirm_delete.as_ref()?;
        let (mut delete, mut cancel) = (false, false);
        let what = match &s.title {
            Some(t) if !t.is_empty() => format!("{t} ({})", s.url),
            _ => s.url.clone(),
        };
        let kind = if s.kind == "list" { format!("list scan of {} pages", s.pages) } else { "scan".to_string() };
        let modal = egui::Modal::new(egui::Id::unique("history-delete-prompt")).show(ctx, |ui| {
            ui.set_width(460.0);
            ui.heading(format!("Delete scan #{}?", s.id));
            ui.add_space(6.0);
            ui.label(format!("This deletes the {kind} from {}: {what}.", s.scanned_at));
            ui.label("Its results and saved page HTML are removed from the scan database. This can't be undone.");
            ui.add_space(10.0);
            ui.horizontal(|ui| {
                if ui.add(crate::icons::button(crate::icons::TRASH, "Delete scan").strong()).clicked() {
                    delete = true;
                }
                if ui.add(crate::icons::button(crate::icons::ARROW_U_UP_LEFT, "Cancel")).clicked() {
                    cancel = true;
                }
            });
        });
        let id = s.id;
        if delete {
            self.confirm_delete = None;
            return Some(id);
        }
        if cancel || modal.should_close() {
            self.confirm_delete = None;
        }
        None
    }

    /// The history view. Returns what the user asked for.
    pub fn ui(&mut self, ui: &mut egui::Ui) -> Option<Action> {
        let c = colors(ui.visuals().dark_mode);
        let mut open = None;
        let mut delete_clicked = None;
        if let Some(id) = self.confirm_ui(ui.ctx()) {
            return Some(Action::Delete(id));
        }
        egui::CentralPanel::default().show(ui, |ui| {
            ui.add_space(6.0);
            ui.heading("Saved scans");
            ui.label(RichText::new("Every finished scan is saved here. Click one to open its results.").color(c.muted));
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                let label = ui.label("Filter:");
                ui.add(egui::TextEdit::singleline(&mut self.filter).hint_text("address, page title or date").desired_width(280.0))
                    .labelled_by(label.id);
                if !self.filter.is_empty() && ui.add(crate::icons::button(crate::icons::X, "Clear filter").icon_only()).clicked() {
                    self.filter.clear();
                }
                if let Some((id, _)) = &self.opening {
                    ui.spinner();
                    ui.label(format!("Opening scan #{id}…"));
                }
            });
            if let Some(e) = &self.open_error {
                ui.label(RichText::new(format!("✖ {e}")).color(c.fail));
            }
            match &self.deleted {
                Some(Ok(id)) => {
                    ui.label(RichText::new(format!("✔ Deleted scan #{id}")).color(c.muted));
                }
                Some(Err(e)) => {
                    ui.label(RichText::new(format!("✖ {e}")).color(c.fail));
                }
                None => {}
            }
            if let Some(e) = &self.error {
                ui.label(RichText::new(format!("✖ {e}")).color(c.fail));
                return;
            }
            ui.add_space(4.0);
            let shown: Vec<usize> = (0..self.rows.len()).filter(|&i| self.matches(&self.rows[i])).collect();
            if self.rows.is_empty() {
                ui.add_space(20.0);
                ui.vertical_centered(|ui| {
                    ui.label(RichText::new("No saved scans yet.").size(16.0));
                    ui.label(RichText::new("Scans are saved here when they finish.").color(c.muted));
                });
                return;
            }
            if shown.is_empty() {
                ui.label(RichText::new("No saved scans match the filter.").color(c.muted));
                return;
            }
            let busy = self.opening.is_some();
            let row_h = ui.text_style_height(&egui::TextStyle::Body) + 10.0;
            TableBuilder::new(ui)
                .id_salt("history-table")
                .striped(true)
                .resizable(true)
                .sense(egui::Sense::click())
                .auto_shrink([false, false])
                .cell_layout(egui::Layout::left_to_right(egui::Align::Center))
                .column(Column::initial(44.0).at_least(36.0))
                .column(Column::initial(130.0).at_least(110.0))
                .column(Column::initial(90.0).at_least(70.0))
                .column(Column::initial(80.0).at_least(64.0))
                .column(Column::initial(250.0).at_least(140.0))
                .column(Column::remainder().at_least(200.0).clip(true))
                .column(Column::exact(44.0))
                .header(row_h, |mut h| {
                    for title in ["#", "Scanned", "Type", "WCAG", "Result", "Page", ""] {
                        h.col(|ui| {
                            ui.strong(title);
                        });
                    }
                })
                .body(|body| {
                    body.rows(row_h, shown.len(), |mut row| {
                        let s = &self.rows[shown[row.index()]];
                        let text = |ui: &mut egui::Ui, t: String, color: Option<Color32>| {
                            let mut rt = RichText::new(t);
                            if let Some(col) = color {
                                rt = rt.color(col);
                            }
                            ui.add(egui::Label::new(rt).truncate().selectable(false));
                        };
                        row.col(|ui| text(ui, s.id.to_string(), Some(c.muted)));
                        row.col(|ui| text(ui, s.scanned_at.clone(), None));
                        row.col(|ui| {
                            let kind = if s.kind == "list" { format!("{} pages", s.pages) } else { "One page".to_string() };
                            text(ui, kind, None)
                        });
                        row.col(|ui| text(ui, format!("{} {}", s.version, s.level), None));
                        row.col(|ui| {
                            if s.kind == "list" {
                                let mut parts = Vec::new();
                                for (n, label, color) in [(s.fails, "fail", c.fail), (s.reviews, "review", c.review), (s.passes, "no failures", c.pass), (s.errors, "couldn't scan", c.fail)] {
                                    if n > 0 {
                                        parts.push((format!("{n} {label}"), color));
                                    }
                                }
                                ui.horizontal(|ui| {
                                    for (i, (t, color)) in parts.into_iter().enumerate() {
                                        if i > 0 {
                                            ui.label(RichText::new("·").color(c.muted));
                                        }
                                        ui.add(egui::Label::new(RichText::new(t).color(color)).selectable(false));
                                    }
                                });
                            } else {
                                let (t, color) = if s.errors > 0 {
                                    ("✖ Couldn't scan", c.fail)
                                } else if s.fails > 0 {
                                    ("✖ Fails", c.fail)
                                } else if s.reviews > 0 {
                                    ("⚠ Needs review", c.review)
                                } else {
                                    ("✔ No failures", c.pass)
                                };
                                text(ui, t.to_string(), Some(color));
                            }
                        });
                        row.col(|ui| {
                            let page = match &s.title {
                                Some(t) if !t.is_empty() => format!("{t} — {}", s.url),
                                _ => s.url.clone(),
                            };
                            let more = if s.kind == "list" && s.depth > 1 { format!("{page} (depth {})", s.depth) } else { page };
                            ui.add(egui::Label::new(more.as_str()).truncate().selectable(false)).on_hover_text(more.as_str());
                        });
                        let mut delete = false;
                        row.col(|ui| {
                            delete = ui
                                .add_enabled(!busy, crate::icons::button(crate::icons::TRASH, &format!("Delete scan #{}", s.id)).icon_only())
                                .clicked();
                        });
                        if delete {
                            delete_clicked = Some(s.clone());
                        } else if row.response().clicked() && !busy {
                            open = Some(s.id);
                        }
                    });
                });
        });
        if delete_clicked.is_some() {
            self.confirm_delete = delete_clicked;
        }
        open.map(Action::Open)
    }
}
