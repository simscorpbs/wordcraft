use super::*;
use crate::versions::VersionInfo;
use wordcraft_doc::{Document, StoryRef};

fn temp(name: &str) -> std::path::PathBuf {
    let path = std::env::temp_dir().join(format!("wordcraft-version-view-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&path);
    std::fs::create_dir_all(&path).unwrap();
    path
}

/// A session on `root/note.docx` whose history has one version, "previous"; the document
/// itself now reads "Unsaved current" and has unsaved changes.
fn session(root: &std::path::Path) -> (Session, String) {
    let file = root.join("note.docx");
    let mut s = Session::new(Document::from_text("previous"));
    s.enable_versions(root.join("versions"), std::sync::Arc::new(|| {})).unwrap();
    s.run("file.save", &json!({"path": file.to_string_lossy()})).unwrap();
    let mut list: Vec<VersionInfo> = Vec::new();
    for _ in 0..1000 {
        list = s.version_infos();
        if !list.is_empty() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    let id = list.first().map(|v| v.id.clone()).unwrap();
    s.run("document.setText", &json!({"text": "current"})).unwrap();
    s.run("caret.docStart", &json!({})).unwrap();
    s.run("text.insert", &json!({"text": "Unsaved "})).unwrap();
    (s, id)
}

fn text(s: &Session) -> String {
    s.doc.plain_text(StoryRef::Body)
}

#[test]
fn a_previous_version_is_read_only_and_closing_it_brings_the_document_back() {
    let root = temp("close");
    let (mut s, id) = session(&root);
    let path = s.path.clone();
    assert!(s.dirty);
    s.run("file.versions", &json!({"open": id})).unwrap();
    assert_eq!(text(&s), "previous");
    assert!(!s.dirty, "the previous version has no changes of its own");
    let e = s.run("text.insert", &json!({"text": "x"})).unwrap_err().to_string();
    assert!(e.contains(READ_ONLY), "{e}");
    assert!(s.run("edit.undo", &json!({})).is_err(), "Undo is refused too");
    assert!(s.run("format.bold", &json!({})).is_err());
    assert_eq!(text(&s), "previous", "nothing changed");
    // Moving and selecting still work.
    s.run("select.all", &json!({})).unwrap();
    s.run("caret.docEnd", &json!({})).unwrap();

    s.run("file.closeVersion", &json!({})).unwrap();
    assert!(s.previous_version().is_none());
    assert_eq!(text(&s), "Unsaved current", "the current document, with its unsaved edit");
    assert_eq!(s.path, path);
    assert!(s.dirty, "its changes are still unsaved, so AutoSave or Save Changes still sees them");
    s.run("text.insert", &json!({"text": "!"})).unwrap();
    assert!(s.run("file.closeVersion", &json!({})).is_err(), "nothing left to close");
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn compare_shows_the_changes_and_restore_still_restores_the_version() {
    let root = temp("compare");
    let (mut s, id) = session(&root);
    s.run("file.versions", &json!({"open": id.clone()})).unwrap();
    let r = s.run("file.compareVersion", &json!({})).unwrap();
    assert_eq!(r["compared"], json!(id));
    assert!(r["changes"].as_u64().unwrap_or(0) > 0, "{r}");
    assert!(!s.doc.revisions.is_empty(), "the differences are tracked changes");
    assert!(s.previous_version().is_some(), "the comparison stays in the previous version's place");
    assert!(s.run("text.insert", &json!({"text": "x"})).is_err(), "and stays read only");
    s.run("file.versions", &json!({"restore": id})).unwrap();
    assert_eq!(text(&s), "previous");
    assert!(s.previous_version().is_none());
    s.run("edit.undo", &json!({})).unwrap();
    assert_eq!(text(&s), "Unsaved current", "Restore is one undo step back to the current document");
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn a_shown_version_leaves_the_files_autosave_choice_alone_and_closing_gives_it_back() {
    let root = temp("autosave");
    let (mut s, id) = session(&root);
    s.set_autosave(false);
    assert_eq!(s.autosave_remembered(), Some(false));
    s.run("file.versions", &json!({"open": id.clone()})).unwrap();
    assert!(s.path.is_none());
    s.run("file.closeVersion", &json!({})).unwrap();
    assert!(!s.autosave, "the file's own switch is back");
    assert_eq!(s.autosave_remembered(), Some(false), "and its remembered choice is unchanged");
    // A switch the file does not remember (on, the default) comes back too.
    s.set_autosave(true);
    assert_eq!(s.autosave_remembered(), None);
    s.run("file.versions", &json!({"open": id.clone()})).unwrap();
    s.run("file.closeVersion", &json!({})).unwrap();
    assert!(s.autosave);
    assert_eq!(s.autosave_remembered(), None, "nothing was written for the default");
    // Restoring from the shown version keeps the switch as well.
    s.set_autosave(false);
    s.run("file.versions", &json!({"open": id.clone()})).unwrap();
    s.run("file.versions", &json!({"restore": id})).unwrap();
    assert!(!s.autosave);
    assert_eq!(s.autosave_remembered(), Some(false));
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn version_commands_need_an_open_version() {
    let mut s = Session::new(Document::from_text("x"));
    assert!(s.run("file.closeVersion", &json!({})).is_err());
    assert!(s.run("file.compareVersion", &json!({})).is_err());
    s.run("text.insert", &json!({"text": "y"})).unwrap();
}
