//! Kashida justification (`w:jc` `lowKashida`, `mediumKashida`, `highKashida`): a justified
//! Arabic line stretches one join in each word with tatweel glyphs instead of only widening its
//! spaces (#1891).

use crate::para::Line;
use crate::{DocLayout, Document, LayoutCache, LayoutOptions, ParaLayout, Placed, display, layout};
use wordcraft_doc::props::{Align, CharProps, Kashida, ParaProps};
use wordcraft_doc::{Paragraph, StoryRef, para_block};

/// Installed fonts that have Arabic letters and the kashida, the first one found is added to
/// the test fonts. The bundled test fonts have no Arabic, so without one of these the layout
/// tests skip, as the other Arabic layout tests do.
const ARABIC_FONTS: &[&str] = &[
    "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf",
    "/usr/share/fonts/truetype/noto/NotoNaskhArabic-Regular.ttf",
    "/usr/share/fonts/opentype/noto/NotoNaskhArabic-Regular.ttf",
    "/System/Library/Fonts/SFArabic.ttf",
    "/System/Library/Fonts/GeezaPro.ttc",
    "C:\\Windows\\Fonts\\arial.ttf",
];

/// The family of an installed font with Arabic letters and the kashida, added to the fonts, or
/// `None` to skip.
fn arabic_family() -> Option<String> {
    crate::test_fonts();
    static FAMILY: std::sync::OnceLock<Option<String>> = std::sync::OnceLock::new();
    FAMILY
        .get_or_init(|| {
            let db = wordcraft_fonts::FontDb::global();
            for path in ARABIC_FONTS {
                let Ok(data) = std::fs::read(path) else { continue };
                if db.add_font(data) == 0 {
                    continue;
                }
                if let Some(face) = db.fallback_for('ب', 0).map(|f| wordcraft_fonts::FaceRef::of(&f))
                    && face.covers(crate::para::TATWEEL)
                    && face.covers('ع')
                {
                    return Some(face.family.to_string());
                }
            }
            None
        })
        .clone()
}

/// Arabic prose, long enough for several justified lines.
const TEXT: &str =
    "يسعدنا أن نرحب بكم في مركز الخدمات حيث نقدم لكم أفضل الحلول بسرعة وكفاءة عالية ونعمل معا من أجل مستقبل أفضل للجميع في كل مكان وزمان";

/// A right-to-left justified paragraph of [`TEXT`] in `family` with the kashida length `kashida`.
fn doc(family: &str, kashida: Kashida) -> Document {
    let chr = CharProps {
        font: Some(family.into()),
        font_cs: Some(family.into()),
        size: Some(14.0),
        size_cs: Some(14.0),
        rtl: Some(true),
        ..Default::default()
    };
    let mut p = Paragraph::with_text(TEXT, chr);
    p.props = ParaProps { bidi: Some(true), align: Some(Align::Justify), kashida: Some(kashida), indent_right: Some(150.0), ..Default::default() };
    let mut d = Document::new();
    d.body = vec![para_block(p)];
    d
}

fn lay(d: &Document) -> DocLayout {
    let mut c = LayoutCache::new();
    layout(d, &mut c, &LayoutOptions::default())
}

fn para(l: &DocLayout) -> &ParaLayout {
    for page in &l.pages {
        for it in &page.items {
            if let Placed::Lines { story: StoryRef::Body, para, .. } = it {
                return para;
            }
        }
    }
    panic!("the paragraph is not laid out");
}

/// The visual extent of a line: its leftmost and rightmost cluster edges.
fn extent(line: &Line) -> (f32, f32) {
    let left = line.vis.iter().map(|v| v.x).fold(f32::MAX, f32::min);
    let right = line.vis.iter().filter(|v| v.w > 0.0).map(|v| v.x + v.w).fold(f32::MIN, f32::max);
    (left, right)
}

fn kashida_total(line: &Line) -> f32 {
    line.kashidas.iter().map(|k| k.1).sum()
}

#[test]
fn a_justified_arabic_line_stretches_its_joins_with_kashidas() {
    let Some(family) = arabic_family() else {
        eprintln!("skipped: no installed font with Arabic letters and the kashida");
        return;
    };
    let plain = lay(&doc(&family, Kashida::None));
    let long = lay(&doc(&family, Kashida::Long));
    let (plain, long) = (para(&plain), para(&long));
    assert!(plain.lines.len() >= 3, "several lines: {}", plain.lines.len());
    assert_eq!(plain.lines.len(), long.lines.len(), "kashidas never change where the lines break");
    assert!(plain.lines.iter().all(|l| l.kashidas.is_empty()), "ordinary justification puts no kashida");
    let (first_plain, first_long) = (&plain.lines[0], &long.lines[0]);
    assert!(!first_long.kashidas.is_empty(), "a full line of Arabic words takes kashidas");
    assert_eq!((first_plain.c0, first_plain.c1), (first_long.c0, first_long.c1), "the same words on the line");
    // Both reach the same two edges: the room went to the joins instead of the spaces.
    let (pl, pr) = extent(first_plain);
    let (ll, lr) = extent(first_long);
    assert!((pl - ll).abs() < 0.05 && (pr - lr).abs() < 0.05, "justified to the same edges: {pl}..{pr} vs {ll}..{lr}");
    // The spaces stay as set: every widened cluster is a letter, and a space is no wider than
    // in the unjustified text.
    for &(k, w) in &first_long.kashidas {
        assert_eq!(long.clusters[k].kind, crate::para::ClKind::Text, "a kashida widens a letter");
        assert!(w > 0.0);
    }
    for k in first_long.c0..first_long.c1 {
        let c = &long.clusters[k];
        if c.kind == crate::para::ClKind::Space && k + 1 < first_long.c1 {
            let v = first_long.vis[k - first_long.c0];
            assert!(v.w <= c.adv + 0.05, "with the longest kashidas a space keeps its own width: {} vs {}", v.w, c.adv);
        }
    }
    // One kashida in a word at most.
    let words = long.clusters[first_long.c0..first_long.c1].iter().filter(|c| c.kind == crate::para::ClKind::Space).count() + 1;
    assert!(first_long.kashidas.len() <= words, "{} kashidas in {words} words", first_long.kashidas.len());
    // The paragraph's last line is not justified, so it takes none.
    assert!(long.lines.last().is_some_and(|l| l.kashidas.is_empty()), "the last line stays as set");
}

#[test]
fn each_kashida_length_stretches_the_letters_more_and_the_spaces_less() {
    let Some(family) = arabic_family() else {
        eprintln!("skipped: no installed font with Arabic letters and the kashida");
        return;
    };
    let total = |k: Kashida| {
        let l = lay(&doc(&family, k));
        kashida_total(&para(&l).lines[0])
    };
    let (short, medium, long) = (total(Kashida::Short), total(Kashida::Medium), total(Kashida::Long));
    assert!(0.0 < short && short < medium && medium < long, "short {short} < medium {medium} < long {long}");
}

#[test]
fn kashidas_are_drawn_as_tatweel_glyphs_that_stand_for_no_text() {
    let Some(family) = arabic_family() else {
        eprintln!("skipped: no installed font with Arabic letters and the kashida");
        return;
    };
    let draws = |k: Kashida| {
        let d = doc(&family, k);
        let l = lay(&d);
        display::page_display(&d, &l.pages[0], &display::DisplayOptions::default())
    };
    let text = |items: &[display::Draw]| -> String {
        items.iter().filter_map(|i| if let display::Draw::Glyphs { text, .. } = i { Some(text.as_str()) } else { None }).collect()
    };
    let tatweels = |items: &[display::Draw]| -> usize {
        items
            .iter()
            .filter_map(|i| match i {
                display::Draw::Glyphs { face, glyphs, text, .. } if text.is_empty() => {
                    let tatweel = face.glyph_for(crate::para::TATWEEL);
                    Some(glyphs.iter().filter(|g| g.0 == tatweel).count())
                }
                _ => None,
            })
            .sum()
    };
    let (plain, long) = (draws(Kashida::None), draws(Kashida::Long));
    assert_eq!(tatweels(&plain), 0, "no kashida drawn without kashida justification");
    assert!(tatweels(&long) > 0, "the stretched joins are drawn");
    assert_eq!(text(&plain), text(&long), "the page's text is the same: a kashida adds no character to copy or search");
    assert!(!text(&long).contains(crate::para::TATWEEL));
}

/// The room shared out between a line's kashida places moves every cluster after each widened
/// letter, and the line's end by all of it.
#[test]
fn stretching_shares_the_room_between_the_places() {
    crate::test_fonts();
    let mut xs = vec![0.0, 10.0, 20.0, 30.0, 40.0, 50.0];
    let out = crate::para::stretch_kashidas(&mut xs, 10, &[10, 12], 8.0);
    assert_eq!(out, vec![(11, 4.0), (13, 4.0)], "each place widens the letter after its join by an equal share");
    assert!(xs.windows(2).all(|w| w[0] <= w[1]), "still in order: {xs:?}");
    assert_eq!(xs[0], 0.0, "nothing before the first widened letter moves");
    assert!((xs[5] - 58.0).abs() < 1e-4, "the line's end moves by all the room: {xs:?}");
    assert!((xs[2] - xs[1] - 14.0).abs() < 1e-4, "the first widened letter takes its share: {xs:?}");
    assert!((xs[4] - xs[3] - 14.0).abs() < 1e-4, "and so does the second: {xs:?}");
    // No room, or no place: nothing moves.
    let mut same = vec![0.0, 10.0, 20.0];
    assert!(crate::para::stretch_kashidas(&mut same, 0, &[0], 0.0).is_empty());
    assert!(crate::para::stretch_kashidas(&mut same, 0, &[], 5.0).is_empty());
    assert!(crate::para::stretch_kashidas(&mut same, 0, &[0], f32::NAN).is_empty());
    assert_eq!(same, vec![0.0, 10.0, 20.0]);
}
