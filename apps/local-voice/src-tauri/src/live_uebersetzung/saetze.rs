use crate::media_translation::sentences::ist_satzende;

pub const PAUSE_MS: u64 = 350;
pub const MAX_WOERTER: usize = 12;
pub const KOMMA: char = ',';

/// Bereiche im unveränderten Quelltext. Unfertiger Rest bleibt bei Teilerkennung
/// offen, bis eine Grenze oder die explizite Pause eintrifft.
pub(super) fn bereiche(text: &str, abschliessen: bool) -> Vec<std::ops::Range<usize>> {
    let mut out = Vec::new();
    let mut start = 0;
    let mut woerter = 0;
    let mut im_wort = false;
    for (i, c) in text.char_indices() {
        if !c.is_whitespace() && !im_wort {
            woerter += 1;
        }
        im_wort = !c.is_whitespace();
        let ende = i + c.len_utf8();
        let naechstes = text[ende..].chars().next();
        let wortende = naechstes.is_none_or(char::is_whitespace);
        let dezimal = text[..i]
            .chars()
            .next_back()
            .is_some_and(|c| c.is_ascii_digit())
            && naechstes.is_some_and(|c| c.is_ascii_digit());
        if ist_satzende(c, &text[start..ende], dezimal, naechstes)
            || (c == KOMMA && !dezimal)
            || (wortende && woerter >= MAX_WOERTER)
        {
            if !text[start..ende].trim().is_empty() {
                out.push(start..ende);
            }
            start = ende;
            woerter = 0;
            im_wort = false;
        }
    }
    if abschliessen && !text[start..].trim().is_empty() {
        out.push(start..text.len());
    }
    out
}
