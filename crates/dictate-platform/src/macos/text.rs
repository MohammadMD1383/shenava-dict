//! Splits text into chunks suitable for `CGEventKeyboardSetUnicodeString`.

/// Many applications silently truncate a keyboard event's string beyond 20 UTF-16 units.
pub const MAX_UNITS_PER_EVENT: usize = 20;

/// UTF-16 chunks of at most `max_units` (at least 2) that never split a surrogate pair.
pub fn utf16_chunks(text: &str, max_units: usize) -> Vec<Vec<u16>> {
    let max_units = max_units.max(2);
    let mut chunks = Vec::new();
    let mut current: Vec<u16> = Vec::with_capacity(max_units);
    for ch in text.chars() {
        let mut buf = [0u16; 2];
        let units = ch.encode_utf16(&mut buf);
        if current.len() + units.len() > max_units {
            chunks.push(std::mem::take(&mut current));
        }
        current.extend_from_slice(units);
    }
    if !current.is_empty() {
        chunks.push(current);
    }
    chunks
}

#[cfg(test)]
mod tests {
    use super::*;

    fn joined(chunks: &[Vec<u16>]) -> String {
        String::from_utf16(&chunks.concat()).unwrap()
    }

    #[test]
    fn empty_text_has_no_chunks() {
        assert!(utf16_chunks("", MAX_UNITS_PER_EVENT).is_empty());
    }

    #[test]
    fn persian_with_zwnj_is_preserved() {
        let text = "می\u{200c}خواهم این جمله‌ی نسبتاً طولانی فارسی را بنویسم";
        let chunks = utf16_chunks(text, MAX_UNITS_PER_EVENT);
        assert!(chunks.iter().all(|c| c.len() <= MAX_UNITS_PER_EVENT));
        assert_eq!(joined(&chunks), text);
    }

    #[test]
    fn surrogate_pairs_are_never_split() {
        // 19 BMP units followed by an astral character must move the pair to the next chunk.
        let text = format!("{}😀b", "a".repeat(19));
        let chunks = utf16_chunks(&text, MAX_UNITS_PER_EVENT);
        assert_eq!(chunks.iter().map(Vec::len).collect::<Vec<_>>(), vec![19, 3]);
        for chunk in &chunks {
            assert!(String::from_utf16(chunk).is_ok());
        }
        assert_eq!(joined(&chunks), text);
    }
}
