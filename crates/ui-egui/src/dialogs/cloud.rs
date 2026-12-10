//! The questions cloud AutoSave asks (simscorpbs/wordcraft fork): what to do when the file was
//! changed, moved or deleted on another device (`ui.saveConflict`), and where to keep a new
//! document when AutoSave is turned on for it (Save to Cloud, as Word offers OneDrive).

use egui::{Context, Ui};
use serde_json::{Value, json};

use craft::ui::buttons::Button;
use craft::ui::contract::{Bind, Props as _, Show as _, ShowContainer as _, clicked};
use craft::ui::dialog::{Dialog, DialogId, DialogResult, DialogStack, StackDialog, dialog_id};
use craft::ui::display::Text;
use craft::ui::runtime::env::Label;
use craft::ui::sections::{DialogRole, FooterButton};
use craft::ui::text::TextField;

use super::host::{DialogHooks, Settle, open_with};
use crate::WordApp;

/// Opens `saveConflict` or `saveToCloud`; any other name opens nothing.
pub(super) fn open(app: &mut WordApp, name: &str, _params: &Value, _parent: Option<DialogId>) -> Option<DialogId> {
    match name {
        "saveConflict" => open_save_conflict(app),
        "saveToCloud" => Some(open_save_to_cloud(app)),
        _ => None,
    }
}

fn label(text: &str) -> Label {
    Label::from(tl!(text).to_string())
}

/// The save conflict question, when AutoSave found one (`None` with no conflict).
pub(crate) fn open_save_conflict(app: &mut WordApp) -> Option<DialogId> {
    let conflict = app.session.cloud.conflict?;
    let missing = conflict == wordcraft_engine::cloud::DiskState::Missing;
    let dialog = SaveConflictDialog { name: app.title_stem(), missing, answer: None };
    Some(open_with(app, None, dialog, DialogHooks { prepare: None, settle: settle_save_conflict }))
}

/// The open save conflict question, if any.
pub(crate) fn pending_save_conflict(app: &WordApp) -> Option<DialogId> {
    app.dialog_host.open_dialogs().into_iter().find(|d| d.key.as_deref() == Some("saveConflict")).map(|d| d.id)
}

/// The answer `ui.saveConflict` takes: keep `both`, keep `mine`, open `theirs`, or decide `later`.
fn settle_save_conflict(app: &mut WordApp, _ctx: &Context, id: DialogId) -> Settle {
    let Some(result) = app.dialog_host.take_by_id::<SaveConflictDialog>(id) else {
        return Settle::Keep;
    };
    let answer = match result {
        DialogResult::Ok(answer) => answer,
        _ => "later",
    };
    if let Err(e) = app.run("ui.saveConflict", json!({"answer": answer})) {
        app.status(e);
    }
    Settle::Done
}

/// AutoSave found the file changed, moved or deleted elsewhere.
pub(crate) struct SaveConflictDialog {
    /// The document's name.
    name: String,
    /// The file is gone (moved or deleted), not changed.
    missing: bool,
    /// The button pressed this pass.
    answer: Option<&'static str>,
}

impl StackDialog for SaveConflictDialog {
    type Result = &'static str;

    fn id(&self) -> DialogId {
        dialog_id("saveConflict")
    }

    fn key(&self) -> Option<&str> {
        Some("saveConflict")
    }

    fn show(&mut self, ui: &mut Ui, _stack: &DialogStack) -> Option<DialogResult<&'static str>> {
        let heading = if self.missing { tl!("{name} was moved or deleted elsewhere") } else { tl!("{name} was changed on another device") };
        let heading = crate::i18n::fmt(heading, &[("name", &self.name)]);
        let missing = self.missing;
        let answer = &mut self.answer;
        let shown = Dialog::new(tl!("AutoSave").to_string()).buttons([FooterButton::new(tl!("Decide later").to_string(), DialogRole::Cancel)]).show(
            ui,
            |ui, _| {
                Text::new(Label::from(heading.clone())).show(ui);
                Text::new(label("AutoSave stopped so that neither version is lost.")).show(ui);
                let choices: &[(&str, &'static str)] = if missing {
                    &[("Save it here again", "mine")]
                } else {
                    Text::new(label("Keep both saves this version as a copy beside the other.")).show(ui);
                    &[("Keep both", "both"), ("Keep this version", "mine"), ("Open the other version", "theirs")]
                };
                for (text, value) in choices {
                    if clicked(&Button::new(label(text)).id_salt(("saveConflict", *value)).show(ui)) {
                        *answer = Some(value);
                    }
                }
            },
        );
        if let Some(value) = self.answer.take() {
            return Some(DialogResult::Ok(value));
        }
        shown.output.closed.map(|_| DialogResult::Cancel)
    }

    fn json_fields(&self) -> Option<Value> {
        Some(json!({"name": self.name, "missing": self.missing}))
    }
}

/// The Save to Cloud question for a new document whose AutoSave is turned on.
pub(crate) fn open_save_to_cloud(app: &mut WordApp) -> DialogId {
    let dialog = SaveToCloudDialog { name: app.title_stem(), roots: app.session.cloud.roots.clone(), picked: None, other: false };
    open_with(app, None, dialog, DialogHooks { prepare: None, settle: settle_save_to_cloud })
}

/// Where Save to Cloud put the document, or Other location.
pub(crate) enum CloudPick {
    /// The file in the cloud folder picked: its provider's documents folder, under a name not taken.
    Folder { path: String },
    /// Save As, then AutoSave.
    Other,
}

fn settle_save_to_cloud(app: &mut WordApp, _ctx: &Context, id: DialogId) -> Settle {
    let Some(result) = app.dialog_host.take_by_id::<SaveToCloudDialog>(id) else {
        return Settle::Keep;
    };
    match result {
        DialogResult::Ok(CloudPick::Folder { path }) => {
            // The folder of the account picked, even when a provider has several.
            let result = app.run("file.save", json!({"path": path})).and_then(|_| app.run("file.autosave", json!({"value": true})));
            if let Err(e) = result {
                app.status(e);
            }
        }
        DialogResult::Ok(CloudPick::Other) => {
            let _ = app.save_as(crate::file_dialogs::AfterSave::AutoSave);
        }
        _ => {}
    }
    Settle::Done
}

/// Turning AutoSave on for a new document: which cloud folder keeps it, under what name.
pub(crate) struct SaveToCloudDialog {
    name: String,
    roots: Vec<wordcraft_engine::cloud::CloudRoot>,
    picked: Option<usize>,
    other: bool,
}

/// The new document's file in `root`'s documents folder: `name` (a `.docx` extension dropped),
/// numbered when that name is taken.
fn cloud_path(root: &wordcraft_engine::cloud::CloudRoot, name: &str) -> String {
    let name = name.trim();
    let stem = name.rsplit_once('.').filter(|(_, extension)| extension.eq_ignore_ascii_case("docx")).map_or(name, |(stem, _)| stem.trim());
    let stem = if stem.is_empty() { "Document" } else { stem };
    let dir = root.save_dir();
    let path = wordcraft_engine::cloud::unique_path(&dir, stem, "docx").unwrap_or_else(|| dir.join(format!("{stem}.docx")));
    path.to_string_lossy().into_owned()
}

impl StackDialog for SaveToCloudDialog {
    type Result = CloudPick;

    fn id(&self) -> DialogId {
        dialog_id("saveToCloud")
    }

    fn key(&self) -> Option<&str> {
        Some("saveToCloud")
    }

    fn show(&mut self, ui: &mut Ui, _stack: &DialogStack) -> Option<DialogResult<CloudPick>> {
        let (name, roots, picked, other) = (&mut self.name, &self.roots, &mut self.picked, &mut self.other);
        let shown = Dialog::new(tl!("Save to Cloud").to_string()).buttons([FooterButton::new(tl!("Cancel").to_string(), DialogRole::Cancel)]).show(
            ui,
            |ui, _| {
                Text::new(label("Where should AutoSave keep this document?")).show(ui);
                TextField::new(label("File name:"), Bind::bound(&mut *name)).id_salt("saveToCloud-name").show(ui);
                for (n, root) in roots.iter().enumerate() {
                    let text = match &root.account {
                        Some(account) => format!("{} ({account})", root.provider.name()),
                        None => root.provider.name().to_string(),
                    };
                    if clicked(&Button::new(Label::from(text)).id_salt(("saveToCloud", root.path.to_string_lossy().into_owned())).show(ui)) {
                        *picked = Some(n);
                    }
                }
                if clicked(&Button::new(label("Other location…")).id_salt("saveToCloud-other").show(ui)) {
                    *other = true;
                }
            },
        );
        if let Some(root) = self.picked.take().and_then(|n| self.roots.get(n)) {
            return Some(DialogResult::Ok(CloudPick::Folder { path: cloud_path(root, &self.name) }));
        }
        if std::mem::take(&mut self.other) {
            return Some(DialogResult::Ok(CloudPick::Other));
        }
        shown.output.closed.map(|_| DialogResult::Cancel)
    }

    fn json_fields(&self) -> Option<Value> {
        Some(json!({"name": self.name, "providers": self.roots.iter().map(|r| r.provider.id()).collect::<Vec<_>>()}))
    }
}
