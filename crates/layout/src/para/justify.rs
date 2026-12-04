use super::model::{ClKind, Cluster};
use super::proof::{ProofRun, lang_at};
use super::{ParaLayout, SOFT_HYPHEN};

/// Word's default hyphenation zone (0.25"), points.
pub(super) const HYPHENATION_ZONE: f32 = wordcraft_doc::DEFAULT_HYPHENATION_ZONE;

/// How much of their width the spaces of a justified line may give up to fit more text (Word
/// 2013+, compatibility mode 15).
const MAX_SPACE_SHRINK: f32 = 0.25;

/// How far a word (with the space before it) may overrun a justified line and still be fitted
/// onto it by shrinking the line's spaces, as a share of its own width.
const MAX_WORD_OVERRUN: f32 = 0.355;

/// How far a justified line's text may run past its right edge, its spaces (`spaces` wide in
/// all) shrinking to make room, when the word now ending the line is `word` wide with the space
/// before it. Measured in Word for Mac (compatibility mode 15, synthetic justified paragraphs):
/// at most a quarter of the spaces' width, and at most 0.355 of the word's own (0.351 to 0.360
/// across words of 2.7 to 80 pt and spaces of 3.3 and 6.7 pt).
pub(super) fn space_room(spaces: f32, word: f32) -> f32 {
    (spaces * MAX_SPACE_SHRINK).min(word.max(0.0) * MAX_WORD_OVERRUN)
}

/// Take `-slack` (an overflow) out of the line's inner spaces from `from` on (after the line's last
/// left/default tab), in proportion to their widths and never more than [`MAX_SPACE_SHRINK`] of them.
/// Trailing spaces hang and are left alone.
///
/// `c0` is the first cluster on the line, and `from` is where space shrinking begins (the cluster
/// following the line's last tab, or `c0` when there are no tabs on the line). `c1` is the end of
/// the line's cluster range.
pub(super) fn shrink_line_spaces(pl: &ParaLayout, xs: &mut [f32], (c0, from): (usize, usize), c1: usize, content_end: f32, slack: f32) {
    let from = from.max(c0);
    let spaces: Vec<(usize, f32)> = (from..c1)
        .filter_map(|k| {
            let c = pl.clusters.get(k).filter(|c| c.kind == ClKind::Space)?;
            (xs.get(k - c0).copied().unwrap_or(f32::MAX) < content_end - 0.01).then_some((k, c.adv))
        })
        .collect();
    let total: f32 = spaces.iter().map(|s| s.1).sum();
    if !total.is_finite() || total <= 0.0 || !slack.is_finite() {
        return;
    }
    let ratio = (-slack / total).clamp(0.0, MAX_SPACE_SHRINK);
    let mut take = 0.0;
    let mut next = spaces.iter().peekable();
    for k in from..c1 {
        if let Some(v) = xs.get_mut(k - c0) {
            *v -= take;
        }
        if let Some((_, adv)) = next.next_if(|s| s.0 == k) {
            take += adv * ratio;
        }
    }
    if let Some(v) = xs.last_mut() {
        *v -= take;
    }
}

/// The hyphen glyph and advance in a style (cached per paragraph).
pub(super) fn hyphen_glyph(pl: &ParaLayout, style: u32, cache: &mut Vec<(u32, u32, f32)>) -> (u32, u32, f32) {
    if let Some(h) = cache.iter().find(|h| h.0 == style) {
        return *h;
    }
    let h = pl
        .styles
        .get(style as usize)
        .and_then(|st| {
            let g = wordcraft_fonts::shape(&st.face, "-", &[], |c| c).into_iter().next()?;
            let k = st.size / st.face.upem.max(1.0) as f32 * st.rc.scale / 100.0;
            Some((style, g.gid, g.x_advance as f32 * k))
        })
        .unwrap_or((style, 0, 0.0));
    cache.push(h);
    h
}

/// Clusters after which a line may end with a hyphen: soft hyphens always, and dictionary or
/// pattern hyphenation points of each word, in the language of its run ([`ProofRun`]), when
/// automatic hyphenation is on (words in capitals only with `caps`). Both are found in `text`, the paragraph as laid out (without what
/// the layout leaves out, [`left_out`]), and `to_para` maps the end of a char there to the
/// paragraph's text.
pub(super) fn hyphenation_points(
    text: &str,
    to_para: impl Fn(usize) -> Option<usize>,
    pl: &ParaLayout,
    auto: bool,
    caps: bool,
    runs: &[ProofRun],
) -> Vec<u32> {
    let mut bytes: Vec<usize> = text.char_indices().filter(|(_, c)| *c == SOFT_HYPHEN).map(|(i, c)| i + c.len_utf8()).collect();
    // Vietnamese words are single syllables and never take a hyphen: no automatic hyphenation in
    // a Vietnamese paragraph, nor in a word written with a Vietnamese-only letter (`Nguyễn`).
    if auto && !wordcraft_proof::vi::looks_vietnamese(text) {
        let lim = wordcraft_proof::hyphen::Limits::default();
        let mut start: Option<usize> = None;
        for (i, c) in text.char_indices().chain(std::iter::once((text.len(), ' '))) {
            let word_char = c.is_alphabetic() || c == '\'' || c == '\u{2019}';
            match (start, word_char) {
                (None, true) => start = Some(i),
                (Some(a), false) => {
                    // The patterns are for Latin-script languages: never hyphenate Persian/Arabic words.
                    // Words in capitals (`NASA`, `README`) only when the document allows it.
                    let all_caps = |w: &str| w.chars().filter(|c| c.is_alphabetic()).all(char::is_uppercase);
                    if let Some(w) = text.get(a..i)
                        && w.chars().count() >= lim.min_word
                        && !w.chars().any(wordcraft_fonts::is_rtl)
                        && !wordcraft_proof::vi::is_vietnamese_word(w)
                        && (caps || !all_caps(w))
                    {
                        // The word's language: its first letter's run, found by its place in `p.text`.
                        let first = w.chars().next().map_or(1, char::len_utf8);
                        let lang = to_para(a + first).map(|e| lang_at(runs, e.saturating_sub(first))).unwrap_or_default();
                        let offs: Vec<usize> = w.char_indices().map(|(o, _)| o).collect();
                        for pt in wordcraft_proof::hyphen::hyphen_points_in(w, &lim, lang) {
                            if let Some(o) = offs.get(pt) {
                                bytes.push(a + o);
                            }
                        }
                    }
                    start = None;
                }
                _ => {}
            }
        }
    }
    let mut bytes: Vec<usize> = bytes.into_iter().filter_map(to_para).collect();
    if bytes.is_empty() {
        return Vec::new();
    }
    bytes.sort_unstable();
    let mut out: Vec<u32> = pl
        .clusters
        .iter()
        .enumerate()
        .filter(|(_, c)| matches!(c.kind, ClKind::Text | ClKind::Marker) && bytes.binary_search(&c.end).is_ok())
        .map(|(i, _)| i as u32)
        .collect();
    out.dedup();
    out
}

/// The kashida (tatweel, U+0640) that stretches an Arabic letter's join.
pub(crate) const TATWEEL: char = '\u{0640}';

/// How an Arabic letter joins its neighbours (Unicode `Joining_Type`, ArabicShaping.txt): whether
/// it joins the letter after it, and whether it joins the one before. Letters outside the table
/// (and every non-Arabic character) join neither, so no kashida is put beside them.
fn joins(c: char) -> (bool, bool) {
    const DUAL: (bool, bool) = (true, true);
    const RIGHT: (bool, bool) = (false, true);
    match u32::from(c) {
        0x0620 | 0x0626 | 0x0628 | 0x062A..=0x062E | 0x0633..=0x063F | 0x0641..=0x0647 | 0x0649 | 0x064A => DUAL,
        0x0622..=0x0625 | 0x0627 | 0x0629 | 0x062F..=0x0632 | 0x0648 => RIGHT,
        0x066E | 0x066F | 0x0678..=0x0687 | 0x069A..=0x06BF | 0x06C1 | 0x06C2 | 0x06CC | 0x06CE | 0x06D0 | 0x06D1 | 0x06FA..=0x06FC | 0x06FF => DUAL,
        0x0671..=0x0673
        | 0x0675..=0x0677
        | 0x0688..=0x0699
        | 0x06C0
        | 0x06C3..=0x06CB
        | 0x06CD
        | 0x06CF
        | 0x06D2
        | 0x06D3
        | 0x06D5
        | 0x06EE
        | 0x06EF => RIGHT,
        _ => (false, false),
    }
}

/// Clusters after which a justified line may stretch a join with a kashida (in order): one in
/// each right-to-left Arabic word, at its last join (the letter before it joins the letter after
/// it, both drawn by glyphs of their own, so not the two halves of a ligature such as لا), where
/// the letter's font has a kashida to draw. `text` is the paragraph's text.
pub(super) fn kashida_points(pl: &ParaLayout, text: &str) -> Vec<u32> {
    let first = |c: &Cluster| text.get(c.start..c.end).and_then(|t| t.chars().next());
    let drawn = |c: &Cluster| c.kind == ClKind::Text && c.g1 > c.g0 && pl.bidi_levels.get(c.start).is_some_and(|l| l % 2 == 1);
    let mut out = Vec::new();
    let mut last_in_word: Option<u32> = None;
    for (k, pair) in pl.clusters.windows(2).enumerate() {
        let [a, b] = pair else { continue };
        if a.kind != ClKind::Text {
            out.extend(last_in_word.take());
            continue;
        }
        let joined = drawn(a)
            && drawn(b)
            && a.end == b.start
            && first(a).is_some_and(|c| joins(c).0)
            && first(b).is_some_and(|c| joins(c).1)
            && pl.styles.get(a.style as usize).is_some_and(|st| st.face.covers(TATWEEL));
        if joined {
            last_in_word = Some(k as u32);
        }
        if b.kind != ClKind::Text || a.break_after {
            out.extend(last_in_word.take());
        }
    }
    out.extend(last_in_word);
    out.dedup();
    out
}

/// The kashida places of a justified line: points ([`kashida_points`]) from `from` (after the
/// line's last tab) whose letter after the join is on the line, before its hanging spaces.
pub(super) fn kashida_places(pl: &ParaLayout, xs: &[f32], (c0, from, c1): (usize, usize, usize), content_end: f32) -> Vec<usize> {
    let lo = pl.kashida_after.partition_point(|&k| (k as usize) < from);
    pl.kashida_after
        .get(lo..)
        .unwrap_or_default()
        .iter()
        .map(|&k| k as usize)
        .take_while(|&k| k + 1 < c1)
        .filter(|&k| xs.get(k + 1 - c0).is_some_and(|x| *x < content_end - 0.01))
        .collect()
}

/// Share `room` out between the kashida `places` of a line whose clusters from `c0` sit at
/// `xs` (logical order, from the paragraph's start edge): each widens the letter after its join,
/// which in right-to-left text puts the room on that letter's far side, against the joined letter
/// before it. Returns each widened cluster with the width added, for the kashidas drawn there.
pub(crate) fn stretch_kashidas(xs: &mut [f32], c0: usize, places: &[usize], room: f32) -> Vec<(usize, f32)> {
    if places.is_empty() || !room.is_finite() || room <= 0.0 {
        return Vec::new();
    }
    let per = room / places.len() as f32;
    let mut add = 0.0;
    let mut next = places.iter().peekable();
    for (i, v) in xs.iter_mut().enumerate() {
        // xs[i] is where cluster c0 + i starts: it moves by every place whose widened letter
        // (the one after the join) is before it.
        while next.next_if(|&&k| k + 2 <= c0 + i).is_some() {
            add += per;
        }
        *v += add;
    }
    places.iter().map(|&k| (k + 1, per)).collect()
}
