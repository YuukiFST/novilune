//! Requests to Windows made from a page, with failures shown in the notice bar.

use std::path::Path;

use gpui::{App, Entity};
use novilune_core::{disk, elevation};

use crate::session::{Notice, Session};

pub fn show_in_explorer(session: &Entity<Session>, path: &Path, cx: &mut App) {
    if let Err(error) = disk::reveal(path) {
        notify(session, "Explorer did not open", "O Explorer não abriu", &error, cx);
    }
}

pub fn reopen_as_admin(session: &Entity<Session>, cx: &mut App) {
    match elevation::relaunch_elevated(&[]) {
        Ok(true) => cx.quit(),
        Ok(false) => {}
        Err(error) => notify(
            session,
            "Could not reopen as administrator",
            "Não foi possível reabrir como administrador",
            &error,
            cx,
        ),
    }
}

/// `C:` for `C:\`.
pub fn drive_label(drive: &Path) -> String {
    let text = drive.display().to_string();
    let text = text.trim_end_matches('\\');
    let name = text.rsplit('\\').next().unwrap_or(text).trim_end_matches(':');
    format!("{name}:")
}

fn notify(session: &Entity<Session>, en: &str, pt: &str, error: &anyhow::Error, cx: &mut App) {
    session.update(cx, |session, cx| {
        let text = session.tr(en, pt).to_owned();
        session.notice = Some(Notice { text, detail: format!("{error:#}") });
        cx.notify();
    });
}
