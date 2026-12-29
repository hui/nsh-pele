fn tildes(text: &str) -> usize {
    text.matches('~').count()
}

// Pairs tildes from the outside in: the first with the last, the second with the one before it.
fn pair_tildes(text: &str) -> String {
    let count = tildes(text);
    if count <= 1 {
        return text.into();
    }
    let lead = usize::from(count % 2 != 0 && text.starts_with('~'));
    let pairs = (count - lead) / 2;
    let mut seen = 0;
    let pair = |c| {
        if c != '~' {
            return c;
        }
        seen += 1;
        let Some(at) = (seen - 1usize).checked_sub(lead) else { return c };
        if at < pairs {
            '<'
        } else if at >= count - lead - pairs {
            '>'
        } else {
            c
        }
    };
    text.chars().map(pair).collect()
}

/// Turns `List~int~` into `List<int>`, with the quirks of Mermaid's parseGenericTypes around commas.
pub fn parse_generic_types(input: &str) -> String {
    if !input.contains('~') {
        return input.into();
    }
    let sets: Vec<&str> = input.split(',').collect();
    let mut output = vec![pair_tildes(sets[0])];
    for pair in sets.windows(2) {
        if tildes(pair[0]) == 1 && tildes(pair[1]) == 1 {
            output.pop();
            output.push(pair_tildes(&pair.join(",")));
        } else {
            output.push(",".into());
            output.push(pair_tildes(pair[1]));
        }
    }
    output.concat()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tildes_become_brackets() {
        for (from, to) in [
            ("List~int~", "List<int>"),
            ("List~List~int~~", "List<List<int>>"),
            ("Map~K, V~", "Map<K, V>"),
            ("~a~b~", "~a<b>"),
            ("a~b", "a~b"),
        ] {
            assert_eq!(parse_generic_types(from), to);
        }
    }
}
