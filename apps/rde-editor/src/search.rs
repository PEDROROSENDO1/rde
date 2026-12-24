//! Busca e substituição de texto para o editor.
//!
//! As posições usam o mesmo contrato do `text_editor` do iced: linha base 0 e
//! coluna em **byte index** dentro da linha. A comparação sem diferenciar
//! maiúsculas/minúsculas é feita por caractere (`char::to_lowercase`), então
//! acentos e caracteres UTF-8 funcionam sem corromper índices de byte.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Match {
    pub line: usize,
    /// Coluna inicial em bytes dentro da linha.
    pub start: usize,
    /// Coluna final (exclusiva) em bytes dentro da linha.
    pub end: usize,
}

fn char_eq(a: char, b: char, match_case: bool) -> bool {
    if match_case {
        a == b
    } else {
        a.to_lowercase().eq(b.to_lowercase())
    }
}

/// Retorna todas as ocorrências de `query` no texto (uma por linha).
pub fn find_matches(text: &str, query: &str, match_case: bool) -> Vec<Match> {
    if query.is_empty() || query.contains('\n') || query.contains('\r') {
        return Vec::new();
    }

    let query_chars: Vec<char> = query.chars().collect();
    let mut matches = Vec::new();

    for (line_index, line) in text.split('\n').enumerate() {
        let chars: Vec<(usize, char)> = line.char_indices().collect();
        if query_chars.len() > chars.len() {
            continue;
        }
        for start_index in 0..=(chars.len() - query_chars.len()) {
            let is_match = query_chars.iter().enumerate().all(|(offset, query_char)| {
                char_eq(chars[start_index + offset].1, *query_char, match_case)
            });
            if !is_match {
                continue;
            }
            let start = chars[start_index].0;
            let end_index = start_index + query_chars.len();
            let end = if end_index < chars.len() {
                chars[end_index].0
            } else {
                line.len()
            };
            matches.push(Match {
                line: line_index,
                start,
                end,
            });
        }
    }

    matches
}

/// Verifica se o texto selecionado corresponde exatamente à busca.
pub fn selection_matches(selection: &str, query: &str, match_case: bool) -> bool {
    let mut selected = selection.chars();
    let mut query_chars = query.chars();
    loop {
        match (selected.next(), query_chars.next()) {
            (Some(a), Some(b)) if char_eq(a, b, match_case) => {}
            (None, None) => return !query.is_empty(),
            _ => return false,
        }
    }
}

/// Substitui todas as ocorrências e devolve o novo texto e a contagem.
pub fn replace_all(
    text: &str,
    query: &str,
    replacement: &str,
    match_case: bool,
) -> (String, usize) {
    if query.is_empty() {
        return (text.to_string(), 0);
    }

    let mut output_lines = Vec::new();
    let mut total = 0usize;

    for line in text.split('\n') {
        let line_matches = find_matches(line, query, match_case);
        if line_matches.is_empty() {
            output_lines.push(line.to_string());
            continue;
        }

        let mut rebuilt = String::with_capacity(line.len());
        let mut cursor = 0usize;
        for found in line_matches {
            if found.start < cursor {
                continue;
            }
            rebuilt.push_str(&line[cursor..found.start]);
            rebuilt.push_str(replacement);
            cursor = found.end;
            total += 1;
        }
        rebuilt.push_str(&line[cursor..]);
        output_lines.push(rebuilt);
    }

    (output_lines.join("\n"), total)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_matches_across_lines_and_accents() {
        let text = "Olá mundo\nmundo OLA\nsem nada";
        let matches = find_matches(text, "olá", false);
        assert_eq!(
            matches,
            vec![Match {
                line: 0,
                start: 0,
                end: 4
            }]
        );

        let upper = find_matches(text, "mundo", false);
        assert_eq!(upper.len(), 2);
        assert_eq!(upper[0].line, 0);
        assert_eq!(upper[1].line, 1);

        let case_sensitive = find_matches(text, "mundo", true);
        assert_eq!(case_sensitive.len(), 2);
        assert!(find_matches(text, "MUNDO", true).is_empty());
    }

    #[test]
    fn match_columns_are_byte_offsets() {
        let text = "açaí caí";
        let matches = find_matches(text, "caí", true);
        assert_eq!(matches.len(), 1);
        let found = matches[0];
        assert_eq!(&text[found.start..found.end], "caí");
    }

    #[test]
    fn selection_matches_respects_case_and_query() {
        assert!(selection_matches("Mundo", "mundo", false));
        assert!(!selection_matches("Mundo", "mundo", true));
        assert!(selection_matches("Mundo", "Mundo", true));
        assert!(!selection_matches("", "", false));
        assert!(!selection_matches("mun", "mundo", false));
    }

    #[test]
    fn replaces_all_occurrences_preserving_newlines() {
        let (text, count) = replace_all("um dois um\nUM tres", "um", "zero", false);
        assert_eq!(count, 3);
        assert_eq!(text, "zero dois zero\nzero tres");

        let (same, none) = replace_all("abc", "xyz", "!", false);
        assert_eq!(none, 0);
        assert_eq!(same, "abc");

        let (empty_query, none) = replace_all("abc", "", "x", false);
        assert_eq!(none, 0);
        assert_eq!(empty_query, "abc");
    }
}
