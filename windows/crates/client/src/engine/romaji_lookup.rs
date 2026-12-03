use std::collections::{HashMap, HashSet};

use shared::RomajiRule;

#[derive(Clone, Debug, Default)]
pub(super) struct RomajiLookup {
    pub(super) max_input_len: usize,
    pub(super) max_multi_char_input_len: usize,
    prefix_set: HashSet<String>,
    strict_prefix_set: HashSet<String>,
    multi_char_prefix_set: HashSet<String>,
    exact_rules: HashMap<String, (String, String)>,
    single_symbol_outputs: HashMap<char, String>,
    single_symbol_output_order: HashMap<char, usize>,
}

impl RomajiLookup {
    pub(super) fn from_rows(rows: &[RomajiRule]) -> Self {
        let mut lookup = Self::default();

        for (row_index, row) in rows.iter().enumerate() {
            let input = row.input.trim();
            if input.is_empty() {
                continue;
            }

            let input_len = input.chars().count();
            lookup.max_input_len = lookup.max_input_len.max(input_len);
            Self::insert_prefixes(input, &mut lookup.prefix_set);
            Self::insert_strict_prefixes(input, &mut lookup.strict_prefix_set);

            let next_input = row.next_input.trim();
            if !row.output.is_empty() {
                lookup
                    .exact_rules
                    .entry(input.to_string())
                    .or_insert_with(|| (row.output.clone(), next_input.to_string()));
            }

            if input_len > 1 {
                lookup.max_multi_char_input_len = lookup.max_multi_char_input_len.max(input_len);
                Self::insert_prefixes(input, &mut lookup.multi_char_prefix_set);
            } else if next_input.is_empty() && !row.output.is_empty() {
                if let Some(symbol) = Self::single_char(input) {
                    lookup
                        .single_symbol_outputs
                        .entry(symbol)
                        .or_insert_with(|| row.output.clone());
                    lookup
                        .single_symbol_output_order
                        .entry(symbol)
                        .or_insert(row_index);
                }
            }
        }

        lookup
    }

    fn insert_prefixes(input: &str, prefixes: &mut HashSet<String>) {
        let mut end = 0;
        for ch in input.chars() {
            end += ch.len_utf8();
            prefixes.insert(input[..end].to_string());
        }
    }

    fn insert_strict_prefixes(input: &str, prefixes: &mut HashSet<String>) {
        let mut end = 0;
        let total = input.len();
        for ch in input.chars() {
            end += ch.len_utf8();
            if end < total {
                prefixes.insert(input[..end].to_string());
            }
        }
    }

    fn single_char(input: &str) -> Option<char> {
        let mut chars = input.chars();
        let ch = chars.next()?;
        chars.next().is_none().then_some(ch)
    }

    pub(super) fn is_strict_prefix(&self, input: &str) -> bool {
        !input.is_empty() && self.strict_prefix_set.contains(input)
    }

    /// Converts an incremental romaji sequence into unconverted kana using the
    /// active romaji table while leaving any trailing incomplete sequence intact.
    pub(super) fn convert_incremental(&self, input: &str) -> String {
        if input.is_empty() || self.exact_rules.is_empty() {
            return input.to_string();
        }

        let mut output = String::with_capacity(input.len() * 2);
        let mut buffer = String::new();

        for ch in input.chars() {
            buffer.push(ch);
            loop {
                if self.strict_prefix_set.contains(&buffer) {
                    break;
                }
                if let Some((kana, next_input)) = self.exact_rules.get(&buffer) {
                    output.push_str(kana);
                    let next = next_input.clone();
                    buffer.clear();
                    if next.is_empty() {
                        break;
                    }
                    buffer.push_str(&next);
                    continue;
                }

                let mut matched = None;
                for (prefix_end, _) in buffer.char_indices().rev() {
                    if prefix_end == 0 {
                        continue;
                    }
                    if let Some((kana, next_input)) = self.exact_rules.get(&buffer[..prefix_end]) {
                        matched = Some((prefix_end, kana.clone(), next_input.clone()));
                        break;
                    }
                }

                if let Some((prefix_end, kana, next_input)) = matched {
                    output.push_str(&kana);
                    let remainder = buffer[prefix_end..].to_string();
                    buffer.clear();
                    buffer.push_str(&next_input);
                    buffer.push_str(&remainder);
                } else {
                    let mut chars = buffer.chars();
                    if let Some(first) = chars.next() {
                        output.push(first);
                        buffer = chars.collect();
                        if buffer.is_empty() {
                            break;
                        }
                    } else {
                        break;
                    }
                }
            }
        }

        output.push_str(&buffer);
        output
    }

    /// Splits a trailing incomplete romaji prefix that is shared by both the
    /// committed-prefix preview and canonical hiragana so newly typed letters
    /// compose cleanly (for example, trailing "k" + "a" -> "か").
    pub(super) fn split_trailing_romaji_prefix<'a>(
        &self,
        preview: &'a str,
        raw_hiragana: &str,
    ) -> (&'a str, &'a str) {
        if preview.is_empty() || raw_hiragana.is_empty() || self.max_input_len <= 1 {
            return (preview, "");
        }

        let max_tail_chars = self.max_input_len.saturating_sub(1);
        let preview_boundaries: Vec<usize> = preview
            .char_indices()
            .rev()
            .take(max_tail_chars)
            .map(|(idx, _)| idx)
            .collect();

        for start in preview_boundaries.into_iter().rev() {
            let tail = &preview[start..];
            if raw_hiragana.ends_with(tail) && self.is_strict_prefix(tail) {
                return (&preview[..start], tail);
            }
        }

        (preview, "")
    }

    pub(super) fn has_romaji_table_context(&self, raw_input_before: &str, symbol: char) -> bool {
        self.has_context(
            raw_input_before,
            symbol,
            self.max_input_len,
            &self.prefix_set,
        )
    }

    pub(super) fn has_multi_character_romaji_context(
        &self,
        raw_input_before: &str,
        symbol: char,
    ) -> bool {
        self.has_context(
            raw_input_before,
            symbol,
            self.max_multi_char_input_len,
            &self.multi_char_prefix_set,
        )
    }

    fn has_context(
        &self,
        raw_input_before: &str,
        symbol: char,
        max_input_len: usize,
        prefixes: &HashSet<String>,
    ) -> bool {
        if max_input_len == 0 || prefixes.is_empty() {
            return false;
        }

        let mut tail: Vec<char> = raw_input_before
            .chars()
            .rev()
            .take(max_input_len.saturating_sub(1))
            .collect();
        tail.reverse();

        let mut combined = String::with_capacity(raw_input_before.len() + symbol.len_utf8());
        for ch in tail {
            combined.push(ch);
        }
        combined.push(symbol);

        combined
            .char_indices()
            .any(|(suffix_start, _)| prefixes.contains(&combined[suffix_start..]))
    }

    pub(super) fn single_symbol_output(&self, symbols: &[char]) -> Option<String> {
        symbols
            .iter()
            .filter_map(|symbol| {
                let order = self.single_symbol_output_order.get(symbol)?;
                let output = self.single_symbol_outputs.get(symbol)?;
                Some((*order, output))
            })
            .min_by_key(|(order, _)| *order)
            .map(|(_, output)| output.clone())
    }
}

#[cfg(test)]
mod tests {
    use super::RomajiLookup;
    use shared::get_default_romaji_rows;

    #[test]
    fn converts_incremental_romaji_with_pending_consonants_and_sokuon() {
        let lookup = RomajiLookup::from_rows(&get_default_romaji_rows());
        assert_eq!(lookup.convert_incremental("k"), "k");
        assert_eq!(lookup.convert_incremental("ka"), "か");
        assert_eq!(lookup.convert_incremental("ky"), "ky");
        assert_eq!(lookup.convert_incremental("kyouha"), "きょうは");
        assert_eq!(lookup.convert_incremental("n"), "n");
        assert_eq!(lookup.convert_incremental("nk"), "んk");
        assert_eq!(lookup.convert_incremental("nka"), "んか");
        assert_eq!(lookup.convert_incremental("nn"), "ん");
        assert_eq!(lookup.convert_incremental("tta"), "った");
        assert_eq!(lookup.convert_incremental("tcha"), "っちゃ");
        assert_eq!(lookup.convert_incremental("z/"), "・");
    }

    #[test]
    fn splits_trailing_romaji_prefix_shared_by_preview_and_hiragana() {
        let lookup = RomajiLookup::from_rows(&get_default_romaji_rows());
        assert_eq!(
            lookup.split_trailing_romaji_prefix("今日はk", "きょうはk"),
            ("今日は", "k")
        );
        assert_eq!(
            lookup.split_trailing_romaji_prefix("今日はky", "きょうはky"),
            ("今日は", "ky")
        );
        assert_eq!(
            lookup.split_trailing_romaji_prefix("今日は", "きょうは"),
            ("今日は", "")
        );
        assert_eq!(
            lookup.split_trailing_romaji_prefix("APIk", "えーぴーあい"),
            ("APIk", "")
        );
    }
}
