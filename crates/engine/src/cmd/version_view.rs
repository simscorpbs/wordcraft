//! A previous version opened from Version History, shown the way Word shows one: it is read
//! only, it can be compared with the current document, and closing it brings the current
//! document back unchanged. Restoring it is `file.versions={"restore":id}`.
//!
//! WordCraft has one document per window, so the previous version takes the window's place
//! while it is shown and the current document waits in [`crate::versions::OpenedVersion`].

use serde_json::{Value, json};

use crate::{CmdError, CmdResult, CommandSpec, Session};

/// Why an edit is refused while a previous version is shown (the status line shows it).
pub const READ_ONLY: &str = "This is a previous version. Restore it or save a copy to make changes.";

/// What still works while a previous version is shown: the file commands (Restore, Save a copy,
/// Close, export, print), the view, moving the insertion point, selecting and copying. Undo and
/// Redo are refused as well: the version has no edits of its own to take back.
fn allowed(id: &str) -> bool {
    id.starts_with("file.") || id.starts_with("view.") || id.starts_with("caret.") || id.starts_with("select.") || id == "edit.copy"
}

/// Refuse command `id` (which changes the document when `mutates`) while a previous version is
/// shown. Called by [`Session::run`] before the command runs.
pub(crate) fn check_before(s: &Session, id: &str, mutates: bool) -> Result<(), CmdError> {
    if s.opened_version.is_none() || allowed(id) {
        return Ok(());
    }
    if mutates || matches!(id, "edit.undo" | "edit.undoTo" | "edit.redo" | "edit.repeat") {
        return Err(CmdError::Disabled(READ_ONLY.into()));
    }
    Ok(())
}

fn no_version(s: &Session) -> Option<&'static str> {
    if s.opened_version.is_none() { Some("no previous version is open") } else { None }
}

/// `file.closeVersion`: stop showing the previous version and go back to the current document,
/// exactly as it was (its unsaved changes, password and AutoSave's disk stamp included).
fn close_version(s: &mut Session, _: &Value) -> CmdResult {
    let Some(opened) = s.opened_version.take() else { return Err(CmdError::Disabled("no previous version is open".into())) };
    let id = opened.info.id.clone();
    s.set_document(opened.original_doc);
    s.path = Some(opened.path);
    s.file_name = None;
    s.password = opened.original_password;
    s.cloud.stamp = opened.original_stamp;
    s.cloud.conflict = opened.original_conflict;
    s.sel = opened.original_sel;
    s.clamp_selection();
    s.dirty = opened.original_dirty;
    // The document's own AutoSave switch. Its file's remembered choice gives it back; only a
    // switch the file does not remember is written, so it outlasts the check after every command.
    s.refresh_autosave();
    if s.autosave != opened.original_autosave {
        s.set_autosave(opened.original_autosave);
    }
    Ok(json!({"closed": id, "path": s.path.as_ref().map(|p| p.to_string_lossy().into_owned())}))
}

/// `file.compareVersion`: show what changed between the previous version (the original) and the
/// current document (the revised one), as tracked changes. The comparison is shown in the
/// previous version's place and stays read only; Save a copy keeps it, and Restore and Close work
/// as before. Takes the comparison settings of `review.compare`.
fn compare_version(s: &mut Session, v: &Value) -> CmdResult {
    let Some(opened) = s.opened_version.as_ref() else { return Err(CmdError::Disabled("no previous version is open".into())) };
    let (path, id, current, password) = (opened.path.clone(), opened.info.id.clone(), opened.original_doc.clone(), opened.original_password.clone());
    let (_, bytes) = s.read_version(&path, &id).map_err(CmdError::Failed)?;
    let (version, _) =
        crate::io::open_bytes_with(&path.to_string_lossy(), &bytes, password.as_ref().map(crate::io::Password::as_str)).map_err(CmdError::Failed)?;
    let mut params = v.as_object().cloned().unwrap_or_default();
    for key in ["path", "text", "original", "showIn"] {
        params.remove(key);
    }
    let shown = s.doc.clone();
    s.doc = version;
    s.doc.ensure_nonempty();
    let result = match super::tools::compare_documents(s, current, false, &Value::Object(params)) {
        Ok(result) => result,
        Err(e) => {
            s.doc = shown;
            return Err(e);
        }
    };
    s.touch();
    s.dirty = false;
    s.relayout();
    s.clamp_selection();
    let mut out = json!({"compared": id});
    if let (Some(out), Some(result)) = (out.as_object_mut(), result.as_object()) {
        out.extend(result.clone());
    }
    Ok(out)
}

pub fn specs() -> Vec<CommandSpec> {
    vec![
        // Pure: going back to the current document and showing a comparison are not edits to
        // undo, and must not land in Repeat or a recorded macro.
        CommandSpec::new("file.closeVersion", "Close", "File › Info › Version History", close_version).when(no_version).pure(),
        CommandSpec::new("file.compareVersion", "Compare", "File › Info › Version History", compare_version)
            .params(r#"{"author"?: string, "caseChanges"?: bool, "whiteSpace"?: bool, "formatting"?: bool, "level"?: "word|character" (as review.compare)}"#)
            .when(no_version)
            .pure(),
    ]
}

#[cfg(test)]
#[cfg(not(target_arch = "wasm32"))]
mod tests;
