use std::sync::LazyLock;

// Gaps and lengths of the ranges of letters, in base 36.
static LETTERS: LazyLock<Vec<(u32, u32)>> = LazyLock::new(|| {
    let mut parts = include_str!("letters.txt").split_whitespace().map(|p| u32::from_str_radix(p, 36).expect("base 36"));
    let mut out = Vec::new();
    let mut end = 0;
    while let (Some(gap), Some(length)) = (parts.next(), parts.next()) {
        let start = end + gap;
        end = start + length;
        out.push((start, end));
    }
    out
});

/// Whether Mermaid's lexers count `c` as a letter outside ASCII.
pub fn is_unicode_letter(c: char) -> bool {
    let code = c as u32;
    if !(0xaa..=0xffdc).contains(&code) {
        return false;
    }
    let after = LETTERS.partition_point(|&(start, _)| start <= code);
    after > 0 && code <= LETTERS[after - 1].1
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn letters_end_where_the_table_says() {
        for c in ['ª', 'é', 'ÿ', '中', '한', 'ﾡ'] {
            assert!(is_unicode_letter(c), "{c}");
        }
        for c in ['a', '«', '×', '÷', '、', '😀'] {
            assert!(!is_unicode_letter(c), "{c}");
        }
    }
}
