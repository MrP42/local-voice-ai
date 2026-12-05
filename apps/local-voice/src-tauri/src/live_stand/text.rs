/// Frozen Unicode White_Space set, identical to VoiceCore; U+200B is content.
pub(super) fn whitespace(c: char) -> bool {
    matches!(c as u32, 0x0009..=0x000D | 0x0020 | 0x0085 | 0x00A0 | 0x1680
        | 0x2000..=0x200A | 0x2028 | 0x2029 | 0x202F | 0x205F | 0x3000)
}

pub(super) fn trim(text: &str) -> &str {
    text.trim_matches(whitespace)
}

pub(super) fn sentence_count(text: &str) -> usize {
    text.split(['.', '!', '?'])
        .filter(|part| !trim(part).is_empty())
        .count()
}

/// First five sentences, at most 1000 Unicode scalars, without normalization.
pub(super) fn short_summary(text: &str) -> String {
    let mut sentences = 0;
    let mut content = false;
    let mut summary = String::new();
    for c in trim(text).chars().take(1000) {
        if sentences == 5 && !whitespace(c) {
            break;
        }
        summary.push(c);
        if matches!(c, '.' | '!' | '?') {
            if content {
                sentences += 1;
                content = false;
            }
        } else if !whitespace(c) {
            content = true;
        }
    }
    trim(&summary).into()
}
