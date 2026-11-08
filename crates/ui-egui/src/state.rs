use super::i18n;

/// How Save in the Save Changes prompt went.
pub(crate) enum PromptSave {
    /// Written, keeping everything: the held-back command may run.
    Saved,
    /// Not saved (a format that doesn't keep everything); the command is cancelled.
    NotSaved,
    /// Web: the browser's save picker finishes later; its ticket ([`async_saves`]).
    Later(u64),
}

/// What [`Services::make_default_app`] did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DefaultApp {
    /// The system's default-apps settings opened; the user picks WordCraft there (Windows).
    SettingsOpened,
    /// WordCraft is now the default app for Word documents (Linux, BSD).
    MadeDefault,
}

/// The answer to "Do you want to save changes?" (`ui.saveChanges`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SaveChoice {
    Save,
    DontSave,
    Cancel,
}

impl SaveChoice {
    pub fn parse(s: &str) -> Option<SaveChoice> {
        Some(match s {
            "save" => SaveChoice::Save,
            "dontSave" => SaveChoice::DontSave,
            "cancel" => SaveChoice::Cancel,
            _ => return None,
        })
    }
}

/// The result of the AutoSave attempt made before a user action replaces or closes a document.
pub(crate) enum AutoSaveBeforeDiscard {
    Saved,
    Conflict,
    NotAttempted,
}

/// AutoSave writes failing one after another ([`WordApp::autosave_tick`]).
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct AutoSaveFailure {
    /// How many writes in a row failed.
    pub(crate) failures: u32,
    /// When (in [`now_ms`] time) the next write may be tried.
    pub(crate) retry_at: f64,
    /// The last error, as `file.cloud` reports it.
    pub(crate) error: String,
    /// The status bar message, taken away once a write succeeds.
    pub(crate) message: String,
}

impl AutoSaveFailure {
    /// The wait before trying again after `failures` failed writes: 5 s, doubling to at most a
    /// minute.
    pub(crate) fn retry_after(failures: u32) -> f64 {
        let doublings = failures.saturating_sub(1).min(4);
        (5_000.0 * f64::from(1u32 << doublings)).min(60_000.0)
    }
}

/// Why AutoSave can't cover the document ([`WordApp::autosave_block`]); the switch is greyed out
/// and its tooltip gives [`AutoSaveBlock::reason`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AutoSaveBlock {
    /// The web app: saving is a download, there is no file to keep writing to.
    Browser,
    /// A new document that has never been saved.
    Unsaved,
    /// A file in a format that can't keep everything (Markdown, plain text, HTML…), by file name.
    Format { name: String },
    /// A file AutoSave can't check before writing: opened from bytes, recovered, or after an
    /// AutoSave write failed; saving it lifts the block.
    NotSavedHere,
    /// Another device or program changed the file (or moved or deleted it, `missing`) since it
    /// was last read or written here; AutoSave waits for the user to choose what to keep.
    Conflict { missing: bool },
}

impl AutoSaveBlock {
    /// What the user (or a script) is told, in the interface language.
    pub fn reason(&self) -> String {
        match self {
            AutoSaveBlock::Browser => {
                tl!("AutoSave isn't available in the browser: it can't write to your files. Save downloads a copy.").to_string()
            }
            AutoSaveBlock::Unsaved => tl!("Save the document to turn on AutoSave").to_string(),
            AutoSaveBlock::Format { name } => i18n::fmt(
                tl!("AutoSave only keeps .docx, .odt and .rtf files; {name} can't keep all formatting. Save as .docx to turn on AutoSave."),
                &[("name", name)],
            ),
            AutoSaveBlock::NotSavedHere => tl!("Save the document to turn on AutoSave (WordCraft couldn't check this file on disk)").to_string(),
            AutoSaveBlock::Conflict { missing: false } => {
                tl!("AutoSave is paused: this file was changed on another device. Click to choose which version to keep.").to_string()
            }
            AutoSaveBlock::Conflict { missing: true } => {
                tl!("AutoSave is paused: this file was moved or deleted elsewhere. Click to choose what to do.").to_string()
            }
        }
    }

    /// Whether Save As can lift the block (everywhere but the browser).
    pub fn save_as_helps(&self) -> bool {
        !matches!(self, AutoSaveBlock::Browser | AutoSaveBlock::Conflict { .. })
    }
}

/// Whether saving to `name` keeps the whole document (the formats `file.save` treats as the
/// document's own file, including macro-enabled documents and templates); anything else is a
/// copy that leaves it unsaved, unless it is the file the document was opened from (#2376).
/// AutoSave writes only these formats.
pub fn keeps_everything(name: &str) -> bool {
    let ext = std::path::Path::new(name).extension().map(|e| e.to_string_lossy().to_ascii_lowercase()).unwrap_or_default();
    matches!(ext.as_str(), "docx" | "docm" | "dotx" | "dotm" | "odt" | "ott" | "fodt" | "rtf" | "json" | "xml")
}
