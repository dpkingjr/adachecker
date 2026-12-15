//! File dialogs that don't block the app's frame.
//!
//! rfd's blocking dialogs run their own event loop inside the frame that opened them. On
//! macOS, resizing such a dialog then sends events back into the app's event handler while it
//! is still busy with that frame, and the app aborts. The async dialogs used here open as a
//! sheet on the app's window and return at once; the app checks each frame whether the user
//! has chosen.

use eframe::egui;
use std::future::Future;
use std::path::PathBuf;
use std::pin::Pin;
use std::sync::Arc;
use std::task::{Context, Poll, Wake, Waker};

/// A dialog that is open, waiting for the user.
pub struct Pending<T> {
    future: Pin<Box<dyn Future<Output = T> + Send>>,
    waker: Waker,
}

/// Wakes the UI (to poll again) when the dialog closes.
struct Repaint(egui::Context);

impl Wake for Repaint {
    fn wake(self: Arc<Self>) {
        self.0.request_repaint();
    }
}

impl<T> Pending<T> {
    fn new(future: impl Future<Output = T> + Send + 'static, ctx: &egui::Context) -> Self {
        Pending { future: Box::pin(future), waker: Waker::from(Arc::new(Repaint(ctx.clone()))) }
    }

    /// The dialog's result once it has closed; `None` while it is still open.
    pub fn poll(&mut self) -> Option<T> {
        match self.future.as_mut().poll(&mut Context::from_waker(&self.waker)) {
            Poll::Ready(result) => Some(result),
            Poll::Pending => None,
        }
    }
}

/// Opens a Save dialog for a PDF. Its result is the chosen path, or `None` if cancelled.
pub fn save_pdf(default_name: &str, ctx: &egui::Context) -> Pending<Option<PathBuf>> {
    let dialog = rfd::AsyncFileDialog::new().set_title("Save PDF report").add_filter("PDF", &["pdf"]).set_file_name(default_name);
    Pending::new(async move { dialog.save_file().await.map(|f| f.path().to_path_buf()) }, ctx)
}

/// Opens an Open dialog for a spreadsheet.
pub fn open_spreadsheet(dir: Option<&PathBuf>, extensions: &[&str], ctx: &egui::Context) -> Pending<Option<PathBuf>> {
    let mut dialog = rfd::AsyncFileDialog::new()
        .set_title("Open a SortSite Excel report")
        .add_filter("Spreadsheets", extensions)
        .add_filter("All files", &["*"]);
    if let Some(dir) = dir {
        dialog = dialog.set_directory(dir);
    }
    Pending::new(async move { dialog.pick_file().await.map(|f| f.path().to_path_buf()) }, ctx)
}
