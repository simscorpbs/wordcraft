//! File › Info › Version History (`file.versions`): the local history kept beside each saved
//! document (simscorpbs/wordcraft fork), and the in-memory versions of older hosts.

use super::{CmdError, CmdResult, Value, json, p};
use crate::Session;
use crate::versions::{OpenedVersion, VersionInfo, local_timestamp};

fn version_json(index: usize, info: &VersionInfo) -> Value {
    json!({
        "index": index,
        "id": info.id.clone(),
        "savedAt": info.saved_at.clone(),
        "author": info.author.clone(),
        "size": info.size,
        // The disk space the version added (shared parts count once); `size` for older entries.
        "stored": info.stored.unwrap_or(info.size),
        "kind": info.kind.id(),
        // Compatibility names used by the former in-memory command.
        "date": info.saved_at.clone(),
        "label": info.kind.id(),
        "storage": info.storage,
        "documentId": info.document_id,
        "supersedes": info.supersedes,
        // Where the version comes from and what it holds: counts and hashes, never text.
        "details": info.details,
    })
}

fn persistent_versions(s: &Session) -> bool {
    #[cfg(not(target_arch = "wasm32"))]
    {
        s.version_store.is_some()
    }
    #[cfg(target_arch = "wasm32")]
    {
        let _ = s;
        false
    }
}

fn version_source(s: &Session) -> Option<std::path::PathBuf> {
    s.opened_version.as_ref().map(|v| v.path.clone()).or_else(|| s.path.clone())
}

fn open_persisted_version(s: &mut Session, id: &str) -> CmdResult {
    let source = version_source(s).ok_or_else(|| CmdError::Disabled("version history needs a saved document".into()))?;
    let (info, bytes) = s.read_version(&source, id).map_err(CmdError::Failed)?;
    let password = s.password.as_ref().map(|value| value.as_str().to_owned());
    let (doc, encrypted) = crate::io::open_bytes_with(&source.to_string_lossy(), &bytes, password.as_deref()).map_err(CmdError::Failed)?;
    let (original_doc, original_sel, original_dirty, original_password, original_stamp, original_conflict, original_autosave) =
        match s.opened_version.as_ref() {
            Some(version) => (
                version.original_doc.clone(),
                version.original_sel.clone(),
                version.original_dirty,
                version.original_password.clone(),
                version.original_stamp.clone(),
                version.original_conflict,
                version.original_autosave,
            ),
            None => (s.doc.clone(), s.sel.clone(), s.dirty, s.password.clone(), s.cloud.stamp.clone(), s.cloud.conflict, s.autosave),
        };
    let stem =
        source.file_stem().map(|name| name.to_string_lossy().into_owned()).filter(|name| !name.is_empty()).unwrap_or_else(|| "Document".into());
    let label = format!("{stem} (version {})", local_timestamp(&info.saved_at));
    s.set_document(doc);
    s.path = None;
    s.file_name = Some(label);
    if encrypted {
        s.password = password.as_deref().map(crate::io::Password::new);
    }
    s.dirty = false;
    s.opened_version = Some(OpenedVersion {
        path: source,
        info: info.clone(),
        original_doc,
        original_sel,
        original_dirty,
        original_password,
        original_stamp,
        original_conflict,
        original_autosave,
    });
    Ok(json!({"opened": info.id, "savedAt": info.saved_at, "name": s.file_name.clone()}))
}

fn restore_persisted_version(s: &mut Session, id: &str) -> CmdResult {
    let source = version_source(s).ok_or_else(|| CmdError::Disabled("version history needs a saved document".into()))?;
    let (info, bytes) = s.read_version(&source, id).map_err(CmdError::Failed)?;
    // While a previous version is shown, the document's own password is the one kept aside.
    let password = match s.opened_version.as_ref() {
        Some(version) => version.original_password.clone(),
        None => s.password.clone(),
    };
    let (doc, _) = crate::io::open_bytes_with(&source.to_string_lossy(), &bytes, password.as_ref().map(crate::io::Password::as_str))
        .map_err(CmdError::Failed)?;
    if s.opened_version.is_some() {
        // The unsaved changes kept below are the document's: they are written with its password.
        s.password = password;
    }
    // The state being replaced stays in the history: unsaved changes are stored first.
    let unsaved = match &s.opened_version {
        Some(previous) => previous.original_dirty.then(|| previous.original_doc.clone()),
        None => s.dirty.then(|| s.doc.clone()),
    };
    if let Some(current) = unsaved {
        s.keep_before_restore(&source, &current);
    }
    let opened = s.opened_version.take();
    if let Some(previous) = &opened {
        // The previous-version window replaced the live document in this single-session host.
        // Put the live document back as the undo target, then apply the selected version.
        s.push_undo("Restore Version", previous.original_doc.clone(), previous.original_sel.clone());
    } else {
        s.checkpoint("Restore Version");
    }
    s.doc = doc;
    s.math = None;
    s.doc.ensure_nonempty();
    s.touch();
    s.relayout();
    s.clamp_selection();
    // The restore is a version at once, with the restored bytes.
    s.record_restore(&source, bytes, &info.id);
    s.version_next_kind = None;
    if let Some(previous) = opened {
        s.path = Some(source);
        s.file_name = None;
        // The document's password and AutoSave's disk stamp come back with it.
        s.password = previous.original_password;
        s.cloud.stamp = previous.original_stamp;
        s.cloud.conflict = previous.original_conflict;
        s.refresh_autosave();
        if s.autosave != previous.original_autosave {
            s.set_autosave(previous.original_autosave);
        }
    }
    Ok(json!({"restored": info.id, "savedAt": info.saved_at}))
}

pub(super) fn versions_command(s: &mut Session, v: &Value) -> CmdResult {
    let Some(object) = v.as_object() else {
        return Err(CmdError::Params("file.versions parameters must be an object".into()));
    };
    for key in object.keys() {
        if !matches!(key.as_str(), "open" | "restore" | "save" | "delete") {
            return Err(CmdError::Params(format!("unknown file.versions parameter `{key}`")));
        }
    }
    if let Some(scope) = v.get("delete") {
        if object.len() > 1 {
            return Err(CmdError::Params("`delete` goes alone".into()));
        }
        let scope = match scope.as_str() {
            Some("document") => crate::versions::DeleteScope::Document,
            Some("all") => crate::versions::DeleteScope::All,
            _ => return Err(CmdError::Params("`delete` is \"document\" (this document's history) or \"all\"".into())),
        };
        if !persistent_versions(s) {
            return Err(CmdError::Disabled("local version history is available on the desktop host".into()));
        }
        let deleted = s.delete_version_history(scope).map_err(CmdError::Failed)?;
        return Ok(json!({"deleted": deleted}));
    }
    let has_open = v.get("open").is_some();
    let restore = v.get("restore").filter(|x| !x.is_null());
    let has_save = v.get("save").is_some();
    // A version id is the local history's; anything else is the in-memory list's index.
    let by_id = restore.is_some_and(Value::is_string);
    if (has_open && (restore.is_some() || has_save)) || (by_id && has_save) {
        return Err(CmdError::Params("choose one of open, restore or save".into()));
    }
    // Validate an index restore before anything is saved: a rejected command must leave the
    // version list as it was, and a `restore` that isn't a non-negative integer is refused.
    let legacy = match restore.filter(|_| !by_id) {
        Some(_) => {
            let i = p::u64(v, "restore").ok_or_else(|| CmdError::Params("restore (non-negative integer) is required".into()))?;
            let i = usize::try_from(i).map_err(|_| CmdError::Params("no such version".into()))?;
            let version = s.versions.get(i).cloned().ok_or_else(|| CmdError::Params("no such version".into()))?;
            // The restore replaces the whole document, including the content the protection kept
            // read-only, so the protection is stopped first: a restore must not go around it.
            crate::cmd::protect::check_version_restore(s)?;
            Some(version)
        }
        None => None,
    };
    if let Some(label) = v.get("save") {
        let label = label.as_str().ok_or_else(|| CmdError::Params("`save` must be a label string".into()))?;
        s.versions.push((label.to_string(), crate::cmd::now_iso(), s.doc.clone()));
        if s.versions.len() > 50 {
            s.versions.remove(0);
        }
    }
    if let Some(open) = v.get("open") {
        let id = open.as_str().ok_or_else(|| CmdError::Params("`open` must be a version id string".into()))?;
        if !persistent_versions(s) {
            return Err(CmdError::Disabled("local version history is available on the desktop host".into()));
        }
        return open_persisted_version(s, id);
    }
    if let Some((_, _, doc)) = legacy {
        s.checkpoint("Restore Version");
        s.doc = doc;
        s.math = None;
        s.doc.ensure_nonempty();
        s.touch();
        s.relayout();
        s.clamp_selection();
        return Ok(Value::Array(
            s.versions.iter().enumerate().map(|(i, (label, date, _))| json!({"index": i, "label": label, "date": date})).collect(),
        ));
    }
    if let Some(restore) = restore {
        crate::cmd::protect::check_version_restore(s)?;
        let id = restore.as_str().ok_or_else(|| CmdError::Params("`restore` must be a version id string or index".into()))?;
        if !persistent_versions(s) {
            return Err(CmdError::Disabled("local version history is available on the desktop host".into()));
        }
        return restore_persisted_version(s, id);
    }
    if v.get("save").is_some() {
        return Ok(Value::Array(
            s.versions.iter().enumerate().map(|(i, (label, date, _))| json!({"index": i, "label": label, "date": date})).collect(),
        ));
    }
    if persistent_versions(s) {
        let list = s.version_infos();
        return Ok(Value::Array(list.iter().enumerate().map(|(i, info)| version_json(i, info)).collect()));
    }
    Ok(Value::Array(s.versions.iter().enumerate().map(|(i, (label, date, _))| json!({"index": i, "label": label, "date": date})).collect()))
}
