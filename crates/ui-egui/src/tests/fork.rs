//! The simscorpbs/wordcraft fork's own interface behaviour: per-file and cloud AutoSave, the save
//! conflict question, the accent colour, the watermark presets and the region's decimal comma.

use super::*;
use egui_kittest::kittest::NodeT;

/// The save conflict question is open.
fn conflict_open(a: &WordApp) -> bool {
    a.dialog_host.open_dialogs().iter().any(|d| d.key.as_deref() == Some("saveConflict"))
}

/// The status bar's message, if any.
fn status_text(a: &WordApp) -> String {
    a.status.as_ref().map(|m| m.text.clone()).unwrap_or_default()
}

/// An app with its AutoSave choices kept in `settings` (as the desktop app keeps them in its
/// settings folder).
fn app_with_settings(settings: &std::path::Path) -> WordApp {
    let mut a = app();
    a.session.enable_autosave_memory(settings.join("autosave.json"));
    a
}

/// AutoSave found the file changed by another program: the window stays open on the question,
/// with the edit kept.
#[test]
fn window_close_autosave_conflict_opens_save_conflict_and_stays_open() {
    let dir = scratch("fork-close-conflict");
    let path = docx_on_disk(&dir, "Draft");
    let mut a = app();
    a.run("file.open", json!({"path": path.to_string_lossy()})).unwrap();
    a.run("file.save", json!({})).unwrap();
    let mut other = app();
    other.run("file.open", json!({"path": path.to_string_lossy()})).unwrap();
    other.run("text.insert", json!({"text": "Other "})).unwrap();
    other.run("file.save", json!({})).unwrap();
    a.run("text.insert", json!({"text": "Mine "})).unwrap();

    assert!(!a.close_requested());
    assert!(conflict_open(&a), "the save conflict question is asked");
    assert!(a.session.dirty);
    assert!(!a.quit_requested);
    let _ = std::fs::remove_dir_all(&dir);
}

/// Save Changes asked while AutoSave was off: once AutoSave writes the file, the question goes
/// away and the close it held goes ahead.
#[test]
fn autosave_closes_save_changes_and_runs_the_pending_action() {
    let dir = scratch("fork-savechanges-autosave");
    let path = docx_on_disk(&dir, "Draft");
    let mut a = app();
    a.run("file.open", json!({"path": path.to_string_lossy()})).unwrap();
    a.run("file.save", json!({})).unwrap();
    a.session.autosave = false;
    a.run("text.insert", json!({"text": "Revised "})).unwrap();
    a.run("file.close", json!({})).unwrap();
    assert_eq!(prompt(&a), Some("saveChanges"));
    a.session.autosave = true;
    a.autosave_tick(monotonic_ms() + 10_000.0);
    assert_eq!(prompt(&a), None);
    assert_eq!(a.session.path, None);
    assert!(!a.session.dirty);
    let saved = wordcraft_engine::io::open_path(&path).unwrap();
    assert!(saved.plain_text(wordcraft_doc::StoryRef::Body).contains("Revised Draft"));
    let _ = std::fs::remove_dir_all(&dir);
}

/// A .docx saved with AutoSave came back with AutoSave off when opened again. A file read from
/// disk, local or in a cloud folder, is covered at once: its disk stamp keeps AutoSave from
/// overwriting a change made elsewhere.
#[test]
fn opened_local_and_cloud_files_are_autosaved_without_saving_first() {
    let dir = scratch("fork-autosave-cloud-open");
    let cloud_dir = dir.join("OneDrive");
    std::fs::create_dir_all(&cloud_dir).unwrap();
    let cloud_path = docx_on_disk(&cloud_dir, "Cloud draft");
    let local_dir = dir.join("local");
    std::fs::create_dir_all(&local_dir).unwrap();
    let local_path = docx_on_disk(&local_dir, "Local draft");
    let root = wordcraft_engine::cloud::CloudRoot {
        provider: wordcraft_engine::cloud::Provider::OneDrive,
        path: cloud_dir,
        account: Some("Personal".into()),
    };
    for (path, text) in [(&cloud_path, "Edited Cloud draft"), (&local_path, "Edited Local draft")] {
        let mut a = app();
        a.session.cloud.roots = vec![root.clone()];
        a.run("file.open", json!({"path": path.to_string_lossy()})).unwrap();
        assert!(a.session.cloud.stamp.is_some(), "{text}: the disk stamp guards the write");
        assert!(a.saved_here() && a.autosaves(), "{text}");
        a.run("text.insert", json!({"text": "Edited "})).unwrap();
        a.autosave_tick(monotonic_ms() + 10_000.0);
        assert!(!a.session.dirty, "{text}");
        let saved = wordcraft_engine::io::open_path(path).unwrap();
        assert!(saved.plain_text(wordcraft_doc::StoryRef::Body).contains(text));
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// The switch is remembered for each file between runs: off stays off when the file is opened
/// again, other files keep the default, Rename keeps the choice, turning it back on forgets it,
/// and none of it changes the document's bytes.
#[test]
fn autosave_is_remembered_per_file_between_runs() {
    let dir = scratch("fork-autosave-remembered");
    let settings = dir.join("settings");
    let path = dir.join("Contract.docx");
    let other_dir = dir.join("other");
    std::fs::create_dir_all(&other_dir).unwrap();
    let other = docx_on_disk(&other_dir, "Other");
    let mut a = app_with_settings(&settings);
    a.run("text.insert", json!({"text": "Draft"})).unwrap();
    a.run("file.save", json!({"path": path.to_string_lossy()})).unwrap();
    assert!(a.autosaves());
    drop(a);

    let mut b = app_with_settings(&settings);
    b.run("file.open", json!({"path": path.to_string_lossy()})).unwrap();
    assert!(b.autosaves(), "reopened in a new run, AutoSave is still on");
    let bytes = std::fs::read(&path).unwrap();
    assert_eq!(b.run("file.autosave", json!({"value": false})).unwrap(), json!({"value": false}));
    assert_eq!(std::fs::read(&path).unwrap(), bytes, "the choice lives in the settings folder, not in the file");
    let cloud = b.run("file.cloud", json!({})).unwrap();
    assert_eq!(cloud["autosave"]["on"], json!(false), "{cloud}");
    assert_eq!(cloud["autosave"]["failing"], Value::Null, "{cloud}");
    drop(b);

    let mut c = app_with_settings(&settings);
    c.run("file.open", json!({"path": path.to_string_lossy()})).unwrap();
    assert!(!c.autosaves() && c.autosave_block().is_none(), "off, and the user can turn it back on");
    c.run("text.insert", json!({"text": "Unsaved "})).unwrap();
    c.autosave_tick(monotonic_ms() + 10_000.0);
    assert!(c.session.dirty, "AutoSave stays off");
    assert_eq!(std::fs::read(&path).unwrap(), bytes);
    c.run("file.close", json!({})).unwrap();
    assert_eq!(prompt(&c), Some("saveChanges"), "with AutoSave off, Save Changes still asks");
    c.run("ui.saveChanges", json!({"answer": "dontSave"})).unwrap();
    c.run("file.open", json!({"path": other.to_string_lossy()})).unwrap();
    assert!(c.autosaves(), "another file keeps the default");
    c.run("file.open", json!({"path": path.to_string_lossy()})).unwrap();
    c.run("file.rename", json!({"name": "Contract signed"})).unwrap();
    drop(c);

    let renamed = dir.join("Contract signed.docx");
    let mut d = app_with_settings(&settings);
    d.run("file.open", json!({"path": renamed.to_string_lossy()})).unwrap();
    assert!(!d.autosaves(), "the renamed file kept its choice");
    d.run("file.autosave", json!({})).unwrap();
    assert!(d.autosaves());
    assert_eq!(d.session.autosave_remembered(), None, "turning it back on forgets the choice");
    drop(d);
    let mut e = app_with_settings(&settings);
    e.run("file.open", json!({"path": renamed.to_string_lossy()})).unwrap();
    assert!(e.autosaves());
    let _ = std::fs::remove_dir_all(&dir);
}

/// Save As gives the new file the switch the document had.
#[test]
fn save_as_carries_the_switch_to_the_new_file() {
    let dir = scratch("fork-autosave-save-as");
    let settings = dir.join("settings");
    let first = docx_on_disk(&dir, "Text");
    let copy = dir.join("Copy.docx");
    let mut a = app_with_settings(&settings);
    a.run("file.open", json!({"path": first.to_string_lossy()})).unwrap();
    a.run("file.autosave", json!({"value": false})).unwrap();
    a.run("file.saveAs", json!({"path": copy.to_string_lossy()})).unwrap();
    assert!(!a.autosaves() && a.autosave_block().is_none());
    drop(a);
    let mut b = app_with_settings(&settings);
    b.run("file.open", json!({"path": copy.to_string_lossy()})).unwrap();
    assert!(!b.autosaves(), "the copy kept the switch the document had");
    let _ = std::fs::remove_dir_all(&dir);
}

/// File › Options › Save › Turn on AutoSave by default, off: a file with no choice of its own
/// opens with AutoSave off; turning the switch on for one file is remembered for it.
#[test]
fn with_the_default_off_only_files_turned_on_are_autosaved() {
    let dir = scratch("fork-autosave-default-off");
    let settings = dir.join("settings");
    let path = docx_on_disk(&dir, "Notes");
    let other = dir.join("other.docx");
    std::fs::copy(&path, &other).unwrap();
    let mut a = app_with_settings(&settings);
    a.run("file.options", json!({"autosaveByDefault": false})).unwrap();
    assert!(!a.session.prefs.autosave_by_default, "kept with the app's settings");
    a.run("file.open", json!({"path": path.to_string_lossy()})).unwrap();
    assert!(!a.autosaves() && a.autosave_block().is_none());
    a.run("text.insert", json!({"text": "Typed "})).unwrap();
    a.autosave_tick(monotonic_ms() + 10_000.0);
    assert!(a.session.dirty, "not written");
    a.run("file.autosave", json!({"value": true})).unwrap();
    a.autosave_tick(monotonic_ms() + 20_000.0);
    assert!(!a.session.dirty, "written once turned on");
    drop(a);

    let mut b = app_with_settings(&settings);
    b.session.set_autosave_by_default(false);
    b.run("file.open", json!({"path": path.to_string_lossy()})).unwrap();
    assert!(b.autosaves(), "the file turned on stays on");
    b.run("file.open", json!({"path": other.to_string_lossy()})).unwrap();
    assert!(!b.autosaves(), "another file follows the default");
    let _ = std::fs::remove_dir_all(&dir);
}

/// A write that fails for a moment (another program holding the file) used to turn AutoSave off
/// until a manual save. It now pauses, says so on the status bar, tries again after a wait and
/// carries on; the switch remembered for the file never changes.
#[test]
fn a_failed_autosave_write_is_tried_again_and_keeps_the_switch() {
    let dir = scratch("fork-autosave-retry");
    let settings = dir.join("settings");
    let path = docx_on_disk(&dir, "Draft");
    let mut a = app_with_settings(&settings);
    a.run("file.open", json!({"path": path.to_string_lossy()})).unwrap();
    a.run("text.insert", json!({"text": "Locked "})).unwrap();
    // Writing fails: a read-only file on Windows, a read-only folder elsewhere.
    let lock = |on: bool| {
        #[cfg(windows)]
        {
            let mut perms = std::fs::metadata(&path).unwrap().permissions();
            perms.set_readonly(on);
            std::fs::set_permissions(&path, perms).unwrap();
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(if on { 0o555 } else { 0o755 })).unwrap();
        }
    };
    lock(true);
    let t = monotonic_ms() + 10_000.0;
    a.autosave_tick(t);
    let locked = std::fs::OpenOptions::new().append(true).open(&path).is_err() || std::fs::File::create(dir.join("probe")).is_err();
    if !locked {
        lock(false);
        let _ = std::fs::remove_dir_all(&dir);
        return; // running with rights that ignore read-only files
    }
    assert!(a.session.dirty, "nothing was written");
    let msg = status_text(&a);
    assert!(msg.contains("AutoSave couldn't write the file") && msg.contains("try again"), "{msg}");
    assert!(a.autosaves() && a.saved_here(), "AutoSave stays on, only paused");
    assert_eq!(a.session.autosave_remembered(), None, "the remembered switch is untouched");
    let cloud = a.run("file.cloud", json!({})).unwrap();
    assert!(cloud["autosave"]["failing"].is_string(), "{cloud}");
    // Not again before the wait, then again with a longer wait.
    a.autosave_tick(t + 3_000.0);
    assert_eq!(a.autosave_failure.as_ref().map(|f| f.failures), Some(1));
    a.autosave_tick(t + 6_000.0);
    assert_eq!(a.autosave_failure.as_ref().map(|f| f.failures), Some(2));
    lock(false);
    a.autosave_tick(t + 12_000.0);
    assert!(a.session.dirty, "still waiting out the second pause");
    a.autosave_tick(t + 20_000.0);
    assert!(!a.session.dirty, "written once the file could be written again");
    assert!(a.autosave_failure.is_none());
    assert!(!status_text(&a).contains("AutoSave couldn't"), "the message went away");
    assert!(wordcraft_engine::io::open_path(&path).unwrap().plain_text(wordcraft_doc::StoryRef::Body).contains("Locked Draft"));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn autosave_retry_waits_grow_to_a_minute() {
    let waits: Vec<f64> = (1..=7).map(AutoSaveFailure::retry_after).collect();
    assert!(waits.windows(2).all(|w| w[1] >= w[0]), "the waits never shrink: {waits:?}");
    assert!(waits[1] > waits[0], "the second wait is longer");
    assert_eq!(waits.last(), Some(&60_000.0), "they stop at a minute");
    assert_eq!(AutoSaveFailure::retry_after(u32::MAX), 60_000.0);
}

/// A file that vanished (unplugged drive, network share gone, moved or deleted from another
/// device) used to be a silent failure retried every few seconds. AutoSave now stops and asks once.
#[test]
fn autosave_stops_and_asks_once_when_the_file_disappears() {
    let dir = scratch("fork-autosave-gone");
    let path = dir.join("gone").join("novel.docx");
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    let mut a = typed();
    a.run("file.save", json!({"path": path.to_string_lossy()})).unwrap();
    std::fs::remove_dir_all(path.parent().unwrap()).unwrap();
    a.run("text.insert", json!({"text": "More "})).unwrap();
    a.autosave_tick(monotonic_ms() + 10_000.0);
    assert!(conflict_open(&a), "AutoSave asks what to do");
    assert_eq!(a.autosave_block(), Some(AutoSaveBlock::Conflict { missing: true }));
    assert!(a.session.dirty);
    assert!(!path.exists(), "nothing was written");

    // Decide later: not retried, and not asked again, until the user chooses.
    a.run("ui.saveConflict", json!({"answer": "later"})).unwrap();
    a.autosave_tick(monotonic_ms() + 20_000.0);
    assert!(!conflict_open(&a));
    assert!(!path.exists());

    // Save it here again.
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    a.show_save_conflict();
    a.run("ui.saveConflict", json!({"answer": "mine"})).unwrap();
    assert!(path.exists());
    assert_eq!(a.autosave_block(), None);
    let _ = std::fs::remove_dir_all(&dir);
}

/// Recent listed one file twice when it was opened as `C:\Docs\A.docx` and `c:/docs/a.docx`
/// (Windows ignores case and accepts both separators).
#[cfg(windows)]
#[test]
fn recent_keeps_one_entry_per_file_however_it_is_spelled() {
    let dir = scratch("fork-recent-spelling");
    let path = docx_on_disk(&dir, "Text");
    let mut a = app();
    a.run("file.open", json!({"path": path.to_string_lossy()})).unwrap();
    let other = path.to_string_lossy().to_uppercase().replace('\\', "/");
    a.run("file.open", json!({"path": other})).unwrap();
    let key = wordcraft_engine::autosave::path_text_key(&path.to_string_lossy());
    let same: Vec<_> = a.ui.recent.iter().filter(|r| wordcraft_engine::autosave::path_text_key(r) == key).collect();
    assert_eq!(same.len(), 1, "{:?}", a.ui.recent);
    let _ = std::fs::remove_dir_all(&dir);
}

/// The interface's accent colour as drawn: the selection fill of a frame's visuals.
fn drawn_accent(a: &mut WordApp) -> egui::Color32 {
    let taken = std::mem::replace(a, app());
    let mut h = crate::test_harness::builder().with_size(egui::vec2(1200.0, 760.0)).build_eframe(|_| taken);
    h.run_steps(2);
    let color = h.ctx.global_style().visuals.selection.bg_fill;
    *a = std::mem::replace(h.state_mut(), app());
    color
}

/// File › Options › General › Accent colour: off by default, applied to the drawn interface,
/// kept across a restart, and a junk value is refused without changing it.
#[test]
fn accent_color_defaults_applies_and_survives_a_restart() {
    let mut a = app();
    assert_eq!(a.ui.accent_color, None, "the theme's own accent by default");
    assert_eq!(a.run("ui.accentColor", json!({})).unwrap()["accentColor"], Value::Null);
    let theme_own = drawn_accent(&mut a);
    a.run("ui.accentColor", json!({"value": "#214288"})).unwrap();
    assert_eq!(a.ui.accent_color.as_deref(), Some("#214288"));
    assert_ne!(drawn_accent(&mut a), theme_own, "the chosen accent is drawn");
    let saved = serde_json::to_string(&a.prefs()).unwrap();
    let mut b = app();
    b.apply_prefs(serde_json::from_str(&saved).unwrap());
    assert_eq!(b.ui.accent_color.as_deref(), Some("#214288"), "kept across a restart");
    assert!(b.run("ui.accentColor", json!({"value": "not-a-colour"})).is_err());
    assert_eq!(b.ui.accent_color.as_deref(), Some("#214288"), "a refused value changes nothing");
    b.run("ui.accentColor", json!({"value": "default"})).unwrap();
    assert_eq!(b.ui.accent_color, None);
    assert!(crate::app::works_without_document("ui.accentColor"));
}

/// The community button is off by default, a ui command, and kept under its own settings key:
/// builds before the option saved `showDiscord: true` every time, which doesn't bring it back.
#[test]
fn the_discord_button_is_off_by_default_and_a_ui_command() {
    let mut a = app();
    assert!(!a.ui.show_discord);
    assert_eq!(a.run("ui.showDiscord", json!({})).unwrap(), json!({"showDiscord": false}));
    for junk in [json!({"value": "no"}), json!({"value": 0}), json!({"value": null})] {
        assert!(a.run("ui.showDiscord", junk).is_err(), "rejects non-booleans");
    }
    assert_eq!(a.run("ui.showDiscord", json!({"value": true})).unwrap(), json!({"showDiscord": true}));
    let saved = serde_json::to_string(&a.prefs()).unwrap();
    assert!(saved.contains(r#""showDiscordButton":true"#), "{saved}");
    let mut b = app();
    b.apply_prefs(serde_json::from_str(&saved).unwrap());
    assert!(b.ui.show_discord, "turned on in Options, it stays on");
    assert!(crate::app::works_without_document("ui.showDiscord"));
}

/// Design › Watermark in another language shows the translated word: clicking it puts that word
/// on the page, not the English the menu is built from. Custom Watermark opens on the document's
/// watermark, so OK doesn't replace it with the default.
#[test]
fn watermark_presets_and_the_dialog_use_the_word_shown() {
    let lang = crate::i18n::Lang::from_code("es").unwrap();
    let shown = crate::i18n::tr(lang, "DRAFT");
    assert_ne!(shown, "DRAFT", "Spanish has its own word");
    let mut a = app();
    a.run("ui.language", json!({"value": "es"})).unwrap();
    let h_app = a;
    let mut h = crate::test_harness::builder().with_size(egui::vec2(1920.0, 900.0)).build_eframe(|_| h_app);
    h.run_steps(2);
    h.state_mut().run("ui.tab", json!({"tab": "Design"})).unwrap();
    h.run_steps(3);
    let menu = crate::i18n::tr(lang, "Watermark");
    h.get_all_by_role_and_label(egui::accesskit::Role::Button, menu).next().expect("the Watermark button").click();
    h.run_steps(3);
    h.query_all(egui_kittest::kittest::By::new().label(shown)).last().expect("the translated preset").click();
    h.run_steps(3);
    let wm = h.state().session.doc.settings.watermark.clone().expect("a watermark");
    assert_eq!(wm.text, shown);

    h.state_mut().run("design.watermark", json!({"text": "SIGILOSO", "diagonal": false})).unwrap();
    h.state_mut().run("ui.dialog", json!({"name": "watermark"})).unwrap();
    h.run_steps(4);
    assert!(h.query_by_value("SIGILOSO").is_some(), "the dialog opens on the document's watermark");
}

/// With File › Options › region set to Brazil, the Paragraph dialog's spacing reads with the decimal
/// comma: the interface's number fields follow the region chosen, not only the document's lengths.
#[test]
fn number_fields_take_the_options_regions_decimal_comma() {
    let mut a = app();
    a.run("text.insert", json!({"text": "Texto"})).unwrap();
    a.run("para.set", json!({"props": {"lineSpacing": {"rule": "multiple", "value": 1.5}}})).unwrap();
    for (region, mark) in [("en-US", "1.5"), ("pt-BR", "1,5")] {
        a.run("file.options", json!({"region": region})).unwrap();
        let mut h = crate::test_harness::builder().with_size(egui::vec2(1440.0, 900.0)).build_eframe(|_| std::mem::replace(&mut a, app()));
        h.run_steps(2);
        h.state_mut().run("ui.dialog", json!({"name": "paragraph"})).unwrap();
        h.run_steps(4);
        let found = h.query_all(egui_kittest::kittest::By::new()).any(|n| n.accesskit_node().value().is_some_and(|v| v.starts_with(mark)));
        assert!(found, "{region}: line spacing written with {mark}");
        let _ = h.state_mut().run("ui.closeDialog", json!({}));
        a = std::mem::replace(h.state_mut(), app());
    }
}

/// File › Options › Save › Version history: the folder, device name and delete buttons are there,
/// and deleting asks once more before anything goes.
#[test]
fn save_version_history_asks_before_deleting() {
    let mut a = app();
    a.run("file.options", json!({"pane": "save"})).unwrap();
    let mut h = crate::test_harness::builder().with_size(egui::vec2(1440.0, 1400.0)).build_eframe(|_| a);
    h.run_steps(4);
    assert!(h.query_by_label_contains("History folder:").is_some());
    assert!(h.query_by_label_contains("Device name in the history:").is_some());
    let question = "Delete every document's version history, in every history folder? This cannot be undone.";
    h.get_by_label("Delete all version history…").click();
    h.run_steps(4);
    assert!(h.query_by_label_contains(question).is_some(), "it asks once more");
    h.get_all_by_label("Cancel").last().expect("the Cancel beside the question").click();
    h.run_steps(4);
    assert!(h.query_by_label_contains(question).is_none(), "Cancel takes the question away");
}
