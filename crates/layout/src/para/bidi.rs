use super::ParaLayout;
use super::model::{ClKind, Line, VisCl};

/// The bidi levels a piece of text is shaped by.
#[derive(Clone, Copy)]
pub(super) enum Dir<'l> {
    /// Paragraph text: the paragraph's levels at the piece's offset.
    Para,
    /// Text laid out on its own (a field result): these levels, by byte of the text.
    Own(&'l [u8]),
    /// Each strong run in its own direction (list labels, ruby, left-to-right results).
    Guess,
}

/// The direction of `c` if it is a strong letter (UAX #9 P2): `Some(true)` right to left.
pub(super) fn strong_rtl(c: char) -> Option<bool> {
    use unicode_bidi::BidiClass::{AL, L, R};
    // In ASCII only the letters are strong (L).
    if c.is_ascii() {
        return c.is_ascii_alphabetic().then_some(false);
    }
    match unicode_bidi::bidi_class(c) {
        R | AL => Some(true),
        L => Some(false),
        _ => None,
    }
}

/// Whether `c` can put text of a left-to-right paragraph out of its typed order: a right-to-left
/// letter, an Arabic number (class AN: Arabic-Indic digits and the Arabic number signs, which W7
/// never turns left to right, UPS-20), or a right-to-left embedding, override or isolate.
fn reorders(c: char) -> bool {
    use unicode_bidi::BidiClass::{AN, RLE, RLI, RLO};
    // Nothing before the Arabic block is any of these, outside the Hebrew letters `is_rtl` takes.
    wordcraft_fonts::is_rtl(c) || (c >= '\u{600}' && matches!(unicode_bidi::bidi_class(c), AN | RLE | RLO | RLI))
}

/// Bidi embedding levels per byte of `text` (UAX #9 rules up to I2), or empty when the
/// paragraph is left to right and nothing in it reads right to left ([`reorders`]).
pub fn bidi_levels(text: &str, rtl_para: bool) -> Vec<u8> {
    if !rtl_para && !text.chars().any(reorders) {
        return Vec::new();
    }
    let level = if rtl_para { unicode_bidi::Level::rtl() } else { unicode_bidi::Level::ltr() };
    let info = unicode_bidi::ParagraphBidiInfo::new(text, Some(level));
    let mut levels: Vec<u8> = info.levels.iter().map(|l| l.number()).collect();
    keep_latin_text_together(text, level.number(), &mut levels);
    levels
}

/// Latin text keeps the digits, spaces and punctuation inside it: "2-naphthol" or "Windows 11"
/// after a Persian word reads as typed, as in Word, instead of "naphthol-2" or "11 Windows"
/// (UAX #9 alone sends a neutral between a Latin letter and a digit to the paragraph's direction,
/// and a digit after Arabic letters becomes an Arabic number) (#2150). The Latin text runs from
/// the word with the first left-to-right letter to the word with the last letter or digit after
/// it, without crossing a right-to-left letter, a tab or an explicit embedding mark; it all takes its
/// letters' level, except sentence punctuation at either end, which stays the paragraph's. The
/// spaces and punctuation between it and the right-to-left text around it then sit between
/// opposite directions and take the paragraph's level (rule N2), so a space after a Persian word
/// stays between the two.
fn keep_latin_text_together(text: &str, base: u8, levels: &mut [u8]) {
    use unicode_bidi::BidiClass::{AL, B, BN, CS, EN, ES, ET, FSI, L, LRE, LRI, LRO, NSM, ON, PDF, PDI, R, RLE, RLI, RLO, S, WS};
    let chars: Vec<(usize, char, unicode_bidi::BidiClass)> = text.char_indices().map(|(i, c)| (i, c, unicode_bidi::bidi_class(c))).collect();
    let stop = |c: &unicode_bidi::BidiClass| matches!(c, R | AL | B | S | LRE | RLE | LRO | RLO | PDF | LRI | RLI | FSI | PDI);
    let sentence_end = |c: char| matches!(c, '.' | ',' | ';' | ':' | '!' | '?' | '…' | '،' | '؛' | '؟');
    // Whether each byte is inside an explicit embedding, override or isolate: the paragraph's
    // level isn't the neutrals' one there. The marks split the segments, so a segment is all in
    // or all out.
    let mut embedded = vec![false; text.len()];
    let mut depth = 0u32;
    for &(i, c, class) in &chars {
        match class {
            LRE | RLE | LRO | RLO | LRI | RLI | FSI => depth = depth.saturating_add(1),
            PDF | PDI => depth = depth.saturating_sub(1),
            B => depth = 0,
            _ => {}
        }
        if let Some(e) = embedded.get_mut(i..i + c.len_utf8()) {
            e.fill(depth > 0);
        }
    }
    for seg in chars.split(|(_, _, c)| stop(c)) {
        let Some(first) = seg.iter().position(|(_, _, c)| *c == L) else { continue };
        // The span ends at the last letter or European digit: an Arabic number (AN) after it keeps
        // its UAX #9 level, so a list of them reads right to left (UPS-20).
        let Some(last) = seg.iter().rposition(|(_, _, c)| matches!(c, L | EN)) else { continue };
        let word_start = seg.get(..first).and_then(|s| s.iter().rposition(|(_, _, c)| *c == WS)).map_or(0, |k| k + 1);
        let start = seg.get(word_start..first).and_then(|s| s.iter().position(|&(_, c, _)| !sentence_end(c))).map_or(first, |k| word_start + k);
        let word_end = seg.get(last..).and_then(|s| s.iter().position(|(_, _, c)| *c == WS)).map_or(seg.len(), |k| last + k);
        let end = seg.get(..word_end).and_then(|s| s.iter().rposition(|&(_, c, _)| !sentence_end(c))).map_or(0, |k| k + 1).max(last + 1);
        let Some(span) = seg.get(start..end) else { continue };
        let mut letter_levels = span.iter().filter(|(_, _, c)| *c == L).filter_map(|&(i, _, _)| levels.get(i).copied());
        let Some(lv) = letter_levels.next() else { continue };
        if !letter_levels.all(|l| l == lv) {
            continue;
        }
        let mut set = |&(i, c, _): &(usize, char, unicode_bidi::BidiClass), to: u8| {
            if let Some(l) = levels.get_mut(i..i + c.len_utf8()) {
                l.fill(to);
            }
        };
        // Combining marks the span starts with belong to the right-to-left letter just before the
        // segment (rule W1): they keep its level, so that letter is shaped with them.
        // A bracket or quote whose partner lies outside the span, and the neutrals touching it,
        // keep their UAX #9 levels (rule N0 for a bracket): see `lone_pairs`.
        let lone = lone_pairs(span);
        let kept = |k: usize| lone.as_ref().is_none_or(|m| !m.get(k).copied().unwrap_or(false));
        span.iter().enumerate().skip_while(|(_, (_, _, c))| *c == NSM).filter(|&(k, _)| kept(k)).for_each(|(_, ch)| set(ch, lv));
        // Inside an explicit embedding the paragraph's level isn't the neutrals' one: leave them.
        if lv > base.saturating_add(1) || seg.first().is_some_and(|&(i, _, _)| embedded.get(i).copied().unwrap_or(false)) {
            continue;
        }
        // A combining mark at the edge belongs to the right-to-left letter before it (rule W1):
        // it keeps that letter's level, so the word is shaped as one run.
        let neutral = |ch: &&(usize, char, unicode_bidi::BidiClass)| matches!(ch.2, WS | ON | CS | ES | ET | BN);
        let before = seg.get(..start).unwrap_or_default().iter().rev().take_while(neutral);
        let after = seg.get(end..).unwrap_or_default().iter().take_while(neutral);
        before.chain(after).for_each(|ch| set(ch, base));
    }
}

/// How a character pairs inside a Latin span: a key its partner shares, and whether it opens,
/// closes, or does either (a straight quote).
#[derive(Clone, Copy, PartialEq)]
enum Side {
    Open,
    Close,
    Either,
}

/// The pairing of `c`: a BD16 bracket (class ON with a Bidi_Paired_Bracket), a guillemet or a
/// quotation mark. Guillemets and quotes are no BD16 pair, yet a lone one inside a Latin span would
/// face the wrong way just as a bracket does (RV1288-2).
fn pairing(c: char, class: unicode_bidi::BidiClass) -> Option<(char, Side)> {
    use unicode_bidi::{BidiDataSource, HardcodedBidiData};
    if class != unicode_bidi::BidiClass::ON {
        return None;
    }
    if let Some(b) = HardcodedBidiData.bidi_matched_opening_bracket(c) {
        return Some((b.opening, if b.is_open { Side::Open } else { Side::Close }));
    }
    match c {
        '«' | '»' => Some(('«', if c == '«' { Side::Open } else { Side::Close })),
        '‹' | '›' => Some(('‹', if c == '‹' { Side::Open } else { Side::Close })),
        '\u{201C}' | '\u{201D}' => Some(('\u{201C}', if c == '\u{201C}' { Side::Open } else { Side::Close })),
        '"' => Some(('"', Side::Either)),
        _ => None,
    }
}

/// Which characters of a Latin span keep their UAX #9 levels instead of the Latin text's: each
/// bracket, guillemet or quotation mark whose partner lies outside the span, and the neutrals
/// between it and the Latin text beside it. `None` when the span holds no such mark (the common
/// case, with no allocation). In "الربع (Q1 إلى Q3)", "نظام ERP (SAP أو Oracle)" or
/// "الربع «Q1 إلى Q3»" the pair holds Arabic text between two Latin runs: each mark is the
/// right-to-left text's, as UAX #9 resolves it (rule N0 for a bracket) and as Word draws it, not
/// its Latin word's (PINS-1206-2). A pair inside the span, as in "(TEU)", stays the Latin text's
/// (#2150). An unmatched bracket, as in "a)", is left to UAX #9 too, as Word draws it.
fn lone_pairs(span: &[(usize, char, unicode_bidi::BidiClass)]) -> Option<Vec<bool>> {
    use unicode_bidi::BidiClass::{BN, CS, ES, ET, ON, WS};
    if !span.iter().any(|&(_, c, class)| pairing(c, class).is_some()) {
        return None;
    }
    // Pair the marks inside the span (UAX #9 BD16, without its stack limit: a span is a few words).
    let mut lone: Vec<bool> = span.iter().map(|&(_, c, class)| pairing(c, class).is_some()).collect();
    let mut open: Vec<(usize, char)> = Vec::new();
    for (k, &(_, c, class)) in span.iter().enumerate() {
        let Some((key, side)) = pairing(c, class) else { continue };
        let partner = open.iter().rposition(|&(_, o)| o == key);
        match (side, partner) {
            (Side::Close | Side::Either, Some(at)) => {
                if let Some(&(o, _)) = open.get(at) {
                    for i in [o, k] {
                        if let Some(l) = lone.get_mut(i) {
                            *l = false;
                        }
                    }
                }
                open.truncate(at);
            }
            (Side::Open | Side::Either, _) => open.push((k, key)),
            (Side::Close, None) => {}
        }
    }
    // The neutrals between a lone mark and the Latin text beside it go with the mark.
    // A mark of a pair inside the span stops it: "((Q1)" keeps its inner pair.
    let neutral = |k: usize| span.get(k).is_some_and(|&(_, c, class)| matches!(class, WS | ON | CS | ES | ET | BN) && pairing(c, class).is_none());
    let marks: Vec<usize> = lone.iter().enumerate().filter(|&(_, &l)| l).map(|(k, _)| k).collect();
    for k in marks {
        let mut j = k;
        while j > 0 && neutral(j - 1) {
            j -= 1;
        }
        let mut e = k + 1;
        while neutral(e) {
            e += 1;
        }
        if let Some(r) = lone.get_mut(j..e) {
            r.fill(true);
        }
    }
    Some(lone)
}

/// Rule L2 of UAX #9: the visual order (left to right) of items with these levels: from the
/// highest level down to the lowest odd one, reverse every run at that level or above.
pub fn visual_order(levels: &[u8]) -> Vec<usize> {
    let mut order: Vec<usize> = (0..levels.len()).collect();
    let Some(min_odd) = levels.iter().copied().filter(|l| l % 2 == 1).min() else { return order };
    let max = levels.iter().copied().max().unwrap_or(0);
    let level_at = |order: &[usize], i: usize| order.get(i).and_then(|&o| levels.get(o)).copied().unwrap_or(0);
    let mut lvl = max;
    while lvl >= min_odd {
        let mut i = 0;
        while i < order.len() {
            if level_at(&order, i) >= lvl {
                let mut j = i;
                while j < order.len() && level_at(&order, j) >= lvl {
                    j += 1;
                }
                if let Some(run) = order.get_mut(i..j) {
                    run.reverse();
                }
                i = j;
            } else {
                i += 1;
            }
        }
        if lvl == 0 {
            break;
        }
        lvl -= 1;
    }
    order
}

/// Make a row's lines as tall as its tallest, and return that height.
pub(super) fn even_row(row: &mut [Line]) -> f32 {
    let h = row.iter().map(|l| l.height).fold(0.0f32, f32::max);
    for l in row {
        l.baseline += h - l.height;
        l.height = h;
    }
    h
}

/// Finish a broken line of a bidirectional paragraph: resolve each cluster's level for the line
/// (UAX #9 rule L1), order the clusters visually (rule L2) and give each its box. `line.xs`
/// arrive in logical order measured from the paragraph's start edge (mirrored for a
/// right-to-left paragraph); afterwards `line.vis` holds the boxes and `xs` their left edges.
pub(super) fn reorder_line(pl: &ParaLayout, line: &mut Line, width: f32) {
    let rtl_para = line.rtl;
    if rtl_para {
        let (l, r) = (line.left, line.right);
        line.left = width - r;
        line.right = width - l;
    }
    let (c0, c1) = (line.c0, line.c1);
    let n = c1.saturating_sub(c0);
    if n == 0 {
        if rtl_para {
            line.xs = line.xs.iter().map(|x| width - x).collect();
        }
        return;
    }
    let para_level = u8::from(rtl_para);
    let mut levels: Vec<u8> = (c0..c1).map(|k| pl.clusters.get(k).and_then(|c| pl.bidi_levels.get(c.start)).copied().unwrap_or(para_level)).collect();
    // L1: tabs and breaks, and the whitespace before them or at the end of the line, take the
    // paragraph level (so trailing spaces stay at the line's end edge).
    let mut trailing = true;
    for (i, k) in (c0..c1).enumerate().rev() {
        let kind = pl.clusters.get(k).map(|c| c.kind);
        let reset = match kind {
            Some(ClKind::Tab | ClKind::LineBreak) => {
                trailing = true;
                true
            }
            Some(ClKind::Space | ClKind::PageBreak | ClKind::ColumnBreak | ClKind::Marker) => trailing,
            _ => {
                trailing = false;
                false
            }
        };
        if reset && let Some(v) = levels.get_mut(i) {
            *v = para_level;
        }
    }
    if !rtl_para && levels.iter().all(|l| *l == 0) {
        return; // A left-to-right line of a paragraph with right-to-left text elsewhere.
    }
    let order = visual_order(&levels);
    let hyph = line.hyphen.map_or(0.0, |h| h.2);
    let mut w: Vec<f32> = (0..n).map(|i| line.xs.get(i + 1).zip(line.xs.get(i)).map_or(0.0, |(b, a)| b - a)).collect();
    if let Some(last) = w.last_mut() {
        *last -= hyph;
    }
    let total: f32 = w.iter().sum();
    let x0 = line.xs.first().copied().unwrap_or(0.0);
    let mut x = if rtl_para { width - x0 - total } else { x0 };
    let mut vis = vec![VisCl { x: 0.0, w: 0.0, level: para_level }; n];
    for &i in &order {
        if let (Some(v), Some(wi), Some(l)) = (vis.get_mut(i), w.get(i), levels.get(i)) {
            *v = VisCl { x, w: *wi, level: *l };
            x += *wi;
        }
    }
    line.vis = vis;
    let end = line.end_x();
    line.xs = line.vis.iter().map(|v| v.x).chain(std::iter::once(end)).collect();
}
