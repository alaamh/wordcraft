//! The view-only lock (`file.viewOnly`): a host that shows a document to someone who may only
//! read it (Ask AI's file panel, its FINDINGS UPS-12) turns the lock on once, after it opens the
//! document. One command, where it took Restrict Editing with a password nobody sees.
//!
//! From then on, for every document of the session, open now or later:
//!
//! - the document is protected read only (Restrict Editing's `readOnly`), and stays so: after
//!   every command the protection is put back if anything (an undo, a newly opened document)
//!   took it away;
//! - Restrict Editing itself is refused, so nothing stops the protection, with any password or
//!   none, and no exception range a document carries (`w:permStart` for everyone) is editable:
//!   every command that changes a document is refused before it runs ([`refusal`]), Undo, Redo
//!   and Save included.
//!
//! Reading, selecting, copying, finding, the views and zoom stay. Nothing lifts the lock: no
//! command turns it off, nothing in a document is read for it, and a host that wants an editor
//! starts a new session (in the browser, a new page load) without it.

use serde_json::Value;

use crate::Session;

/// Why a command is refused while the lock is on.
pub const VIEW_ONLY: &str = "the document is view only";

/// Commands refused although they are not edits by kind: Save writes the document's own file,
/// Undo and Redo would take back or bring back edits made before the lock.
const REFUSED: &[&str] = &["file.save", "edit.undo", "edit.undoTo", "edit.redo", "edit.repeat"];

/// Why the lock refuses command `id` with `params` now, or `None` when it lets it run.
pub fn refusal(s: &Session, id: &str, params: &Value) -> Option<&'static str> {
    if !s.view_only {
        return None;
    }
    if id == "file.viewOnly" {
        return None;
    }
    // Restrict Editing: only its state, asked for with no parameters.
    if id == "review.restrict" {
        return params.as_object().is_some_and(|o| !o.is_empty()).then_some(VIEW_ONLY);
    }
    let mutates = s.registry.get(id).is_some_and(|spec| spec.mutates);
    (mutates || REFUSED.contains(&id)).then_some(VIEW_ONLY)
}

impl Session {
    /// Whether the view-only lock is on.
    pub fn view_only(&self) -> bool {
        self.view_only
    }

    /// Turn the lock on for the rest of the session and protect the open document.
    pub(crate) fn lock_view_only(&mut self) {
        self.view_only = true;
        self.hold_view_only();
    }

    /// The open document read only again, if a command took the protection away.
    pub(crate) fn hold_view_only(&mut self) {
        if !self.view_only {
            return;
        }
        let st = &mut self.doc.settings;
        if st.protection.as_deref() != Some("readOnly") {
            st.protection = Some("readOnly".to_string());
            st.protect_formatting = false;
        }
    }
}
