//! The view-only lock in the app (`file.viewOnly`, `VIEW_ONLY_HIDES`, FINDINGS UPS-12 and UPS-14
//! in Ask AI): no File tab, Share, editing mode, command search, account or Discord, and no key
//! brings them back; Escape never leaves Full Screen View. And the page hears whether a document
//! it sent opened.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::cell::RefCell;
use std::rc::Rc;

use egui_kittest::kittest::Queryable;
use serde_json::json;
use wordcraft_engine::Session;

use craft::platform::open::DroppedFile;

use crate::{Services, WordApp};

fn harness(a: WordApp) -> egui_kittest::Harness<'static, WordApp> {
    let mut h = crate::test_harness::builder().with_size(egui::vec2(1440.0, 900.0)).build_eframe(|_| a);
    h.run_steps(4);
    h
}

fn app() -> WordApp {
    let mut a = WordApp::new(Session::new(wordcraft_doc::Document::from_text("A document to read.")), Services::default());
    a.ui.show_discord = true;
    a
}

const HIDDEN: &[&str] = &["File", "Share", "Search commands and help", "Discord", "Account"];

fn none_drawn(h: &egui_kittest::Harness<'static, WordApp>) {
    for label in HIDDEN {
        assert!(h.query_all_by_label(label).next().is_none(), "{label} is drawn while view only");
    }
    assert!(!h.state().ui.backstage, "the File tab is open");
}

#[test]
fn unlocked_the_file_tab_share_and_the_search_are_there() {
    let h = harness(app());
    for label in ["File", "Share", "Search commands and help"] {
        assert!(h.query_all_by_label(label).next().is_some(), "{label}");
    }
}

#[test]
fn locked_the_file_tab_share_search_and_discord_are_not_there_and_nothing_brings_them_back() {
    let mut a = app();
    a.run("file.viewOnly", json!({})).unwrap();
    let mut h = harness(a);
    none_drawn(&h);
    for (id, params) in [
        ("ui.backstage", json!({"value": true})),
        ("ui.backstage", json!({"value": true, "page": "options"})),
        ("tools.search", json!({})),
        ("ui.discord", json!({})),
        ("ui.tab", json!({"tab": "File"})),
    ] {
        assert!(h.state_mut().run(id, params).is_err(), "{id} ran while view only");
        h.run_steps(2);
        none_drawn(&h);
    }
    // Opened from inside anyway, and the keys for File and Search.
    h.state_mut().ui.backstage = true;
    h.run_steps(2);
    none_drawn(&h);
    h.key_press_modifiers(egui::Modifiers::ALT, egui::Key::F);
    h.key_press_modifiers(egui::Modifiers::ALT, egui::Key::Q);
    h.key_press(egui::Key::Escape);
    h.run_steps(3);
    none_drawn(&h);
    // Typing is refused.
    let before = h.state().session.doc.clone();
    h.event(egui::Event::Text("typed".into()));
    h.run_steps(2);
    assert!(h.state().session.doc == before, "the locked document changed");
}

#[test]
fn escape_never_leaves_full_screen_view_and_its_bar_has_no_search() {
    let mut a = app();
    a.run("file.viewOnly", json!({})).unwrap();
    a.run("view.fullScreenView", json!({"value": true})).unwrap();
    let mut h = harness(a);
    none_drawn(&h);
    for _ in 0..3 {
        h.key_press(egui::Key::Escape);
        h.run_steps(2);
    }
    assert!(h.state().session.view.full_screen_view, "Escape left Full Screen View");
    none_drawn(&h);
    // Unlocked, Escape leaves it, as before.
    let mut b = app();
    b.run("view.fullScreenView", json!({"value": true})).unwrap();
    let mut h = harness(b);
    h.key_press(egui::Key::Escape);
    h.run_steps(3);
    assert!(!h.state().session.view.full_screen_view);
}

/// What the page heard about each document it sent: (name, opened or why not).
type Heard = Rc<RefCell<Vec<(String, Result<(), String>)>>>;

#[test]
fn a_document_from_the_page_says_whether_it_opened() {
    let heard: Heard = Rc::default();
    let to = heard.clone();
    let services = Services {
        on_opened: Some(Box::new(move |name: &str, r: Result<(), &str>| to.borrow_mut().push((name.to_string(), r.map_err(str::to_string))))),
        ..Default::default()
    };
    let mut a = WordApp::new(Session::new(wordcraft_doc::Document::from_text("Before.")), services);
    // What the page sends arrives as a dropped file with its bytes (the web bridge's `deliver_open`).
    let sent = |name: &str, bytes: &[u8]| DroppedFile { path: None, name: name.into(), bytes: Some(bytes.to_vec().into()) };
    a.open_dropped(&[sent("notes.txt", b"Sent by the page.")]);
    assert!(a.session.doc.plain_text(wordcraft_doc::StoryRef::Body).contains("Sent by the page."));
    a.open_dropped(&[sent("junk.docx", b"PK\x03\x04 not a document")]);
    let heard = heard.borrow().clone();
    assert_eq!(heard.len(), 2, "{heard:?}");
    assert_eq!(heard[0], ("notes.txt".to_string(), Ok(())));
    assert!(heard[1].0 == "junk.docx" && heard[1].1.is_err(), "{heard:?}");
    assert!(a.session.doc.plain_text(wordcraft_doc::StoryRef::Body).contains("Sent by the page."), "what was shown stays");
}
