//! The view-only lock (`file.viewOnly`, `crate::view_only`): one command makes the document
//! read only for the rest of the session, and nothing lifts it (FINDINGS UPS-12 in Ask AI).

use serde_json::{Value, json};
use wordcraft_doc::{Pos, StoryRef};

use crate::Session;

fn run(s: &mut Session, id: &str, v: Value) -> Value {
    s.run(id, &v).unwrap_or_else(|e| panic!("{id}: {e}"))
}

fn refused(s: &mut Session, id: &str, v: Value) {
    let e = s.run(id, &v).expect_err(id).to_string();
    assert!(e.contains(crate::view_only::VIEW_ONLY), "{id}: {e}");
}

fn text(s: &Session) -> String {
    s.doc.plain_text(StoryRef::Body)
}

/// A document with an edit to undo and a region everyone may edit, locked as a host locks it.
fn locked() -> Session {
    let mut s = Session::new(wordcraft_doc::Document::from_text("Title\nOpen to all\nEnd."));
    s.sel = crate::Selection { anchor: Pos::body(1, 0), focus: Pos::body(1, 11) };
    run(&mut s, "review.restrict", json!({"exception": "add"}));
    run(&mut s, "caret.docEnd", json!({}));
    run(&mut s, "text.insert", json!({"text": " Typed before."}));
    assert_eq!(run(&mut s, "file.viewOnly", json!({})), json!({"viewOnly": true}));
    s
}

#[test]
fn one_command_makes_it_read_only_and_every_edit_is_refused() {
    let mut s = locked();
    let before = text(&s);
    assert_eq!(s.doc.settings.protection.as_deref(), Some("readOnly"));
    assert!(s.view_only());
    refused(&mut s, "text.insert", json!({"text": "x"}));
    refused(&mut s, "format.bold", json!({}));
    refused(&mut s, "edit.undo", json!({}));
    refused(&mut s, "edit.redo", json!({}));
    refused(&mut s, "file.save", json!({}));
    // Inside the region a document lets everyone edit, too.
    s.sel = crate::Selection::caret(Pos::body(1, 2));
    refused(&mut s, "text.insert", json!({"text": "x"}));
    refused(&mut s, "text.backspace", json!({}));
    assert_eq!(text(&s), before, "the locked document changed");
}

#[test]
fn nothing_lifts_it() {
    let mut s = locked();
    for params in [json!({"stop": true}), json!({"stop": true, "password": ""}), json!({"mode": "none"}), json!({"mode": "comments"})] {
        refused(&mut s, "review.restrict", params);
    }
    assert!(s.run("file.viewOnly", &json!({"on": false})).is_err(), "the lock is turned off");
    assert!(s.view_only());
    // Its state can still be read, and the lock asked for again.
    assert_eq!(run(&mut s, "review.restrict", json!({}))["protection"], "readOnly");
    assert_eq!(run(&mut s, "file.viewOnly", json!({})), json!({"viewOnly": true}));
    // Taken away underneath, the protection comes back after the next command.
    s.doc.settings.protection = None;
    run(&mut s, "caret.docStart", json!({}));
    assert_eq!(s.doc.settings.protection.as_deref(), Some("readOnly"));
}

#[test]
fn reading_moving_and_the_views_still_run() {
    let mut s = locked();
    for (id, params) in [
        ("caret.docStart", json!({})),
        ("select.all", json!({})),
        ("edit.copy", json!({})),
        ("view.pageWidth", json!({})),
        ("view.fullScreenView", json!({"value": true})),
        ("view.fullScreenView", json!({"value": false})),
        ("file.info", json!({})),
    ] {
        run(&mut s, id, params);
    }
}

#[test]
fn a_document_opened_after_it_is_read_only_too() {
    let mut s = locked();
    run(&mut s, "file.new", json!({}));
    assert_eq!(s.doc.settings.protection.as_deref(), Some("readOnly"), "the new document");
    refused(&mut s, "text.insert", json!({"text": "x"}));
}

#[test]
fn unlocked_the_same_edits_run() {
    let mut s = Session::new(wordcraft_doc::Document::from_text("Title"));
    run(&mut s, "text.insert", json!({"text": "x"}));
    run(&mut s, "edit.undo", json!({}));
    assert!(!s.view_only());
    assert_eq!(s.doc.settings.protection, None);
}
