//! Non-blocking native file dialogs.
//!
//! rfd dialogs block the calling thread until closed. Running one on the
//! egui thread (or spawning a thread and `join`ing it) freezes the event
//! loop and the compositor reports "Not responding". This runs the dialog
//! on a worker thread and hands the result back through egui temp memory,
//! polled on later frames.

use std::path::PathBuf;
use std::sync::{Arc, Mutex};

/// `None` = dialog still open; `Some(r)` = finished with result `r`.
type Slot = Arc<Mutex<Option<Option<PathBuf>>>>;

/// Open a dialog on a worker thread under `id`. Ignored if one is already open for `id`.
pub fn spawn<F>(ctx: &egui::Context, id: egui::Id, pick: F)
where
    F: FnOnce() -> Option<PathBuf> + Send + 'static,
{
    if is_open(ctx, id) {
        return;
    }
    let slot: Slot = Arc::new(Mutex::new(None));
    ctx.data_mut(|d| d.insert_temp(id, slot.clone()));
    let ctx = ctx.clone();
    std::thread::spawn(move || {
        let r = pick();
        if let Ok(mut s) = slot.lock() {
            *s = Some(r);
        }
        ctx.request_repaint();
    });
}

/// True while a dialog for `id` is open.
pub fn is_open(ctx: &egui::Context, id: egui::Id) -> bool {
    ctx.data(|d| d.get_temp::<Slot>(id))
        .map(|s| s.lock().map(|g| g.is_none()).unwrap_or(false))
        .unwrap_or(false)
}

/// Take the picked path once the dialog has closed (`None` while open, cancelled, or idle).
pub fn take(ctx: &egui::Context, id: egui::Id) -> Option<PathBuf> {
    let slot = ctx.data(|d| d.get_temp::<Slot>(id))?;
    let done = slot.lock().ok()?.take()?;
    ctx.data_mut(|d| d.remove::<Slot>(id));
    done
}
