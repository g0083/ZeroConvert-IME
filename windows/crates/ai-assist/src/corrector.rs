//! Corrector inference and the evidence needed for reversible automatic correction.
//! This module runs on the assistance worker, never on a composition mutation.
use super::*;
use shared::assist_policy::AutoTypoCorrectionStrength;
use std::collections::VecDeque;

const MAX_INPUT: usize = 128;
type CacheKey = (String, u16, String, String, u64);
static CACHE: Mutex<VecDeque<(CacheKey, String)>> = Mutex::new(VecDeque::new());

pub fn clear_cache() {
    if let Ok(mut cache) = CACHE.lock() {
        cache.clear();
    }
}

/// Bounded diagnostic evidence for a proposed reading change. A surface with
/// no dictionary reading is not evidence of the user's intended keystrokes.
pub fn reading_change_distance(input: &str, surface: &str) -> Option<usize> {
    if input.chars().count() > MAX_INPUT || surface.chars().count() > MAX_INPUT {
        return None;
    }
    let source_reading = if input.chars().any(|c| ('一'..='鿿').contains(&c)) {
        super::reading_check::reading_for_surface(input)?
    } else {
        input.to_owned()
    };
    if surface.chars().all(|c| {
        ('ぁ'..='ゖ').contains(&c)
            || ('ァ'..='ヶ').contains(&c)
            || "ー、。！？!?・".contains(c)
            || c.is_ascii_digit()
            || ('０'..='９').contains(&c)
    }) {
        Some(super::damerau_levenshtein_distance(
            &katakana_to_hiragana(&source_reading),
            &katakana_to_hiragana(surface),
        ))
    } else {
        super::reading_check::min_reading_distance(surface, &source_reading)
    }
}

fn supported_reading_change(input: &str, surface: &str) -> bool {
    // A single malformed romaji syllable or transposition can affect up to three kana.
    // This is evidence for a proposal only; automatic application still needs independent proof.
    input.chars().any(|c| {
        ('ぁ'..='ゖ').contains(&c) || ('ァ'..='ヶ').contains(&c) || ('一'..='鿿').contains(&c)
    }) && reading_change_distance(input, surface)
        .is_some_and(|distance| (1..=3).contains(&distance))
}

pub(super) fn explicit_typo_surface(input: &str) -> Option<&'static str> {
    let reading = katakana_to_hiragana(input);
    super::TYPO_TABLE.iter().find_map(|&(typo, surface)| {
        (katakana_to_hiragana(typo) == reading
            && katakana_to_hiragana(surface) != reading
            && !super::reading_check::has_same_reading(surface, input))
        .then_some(surface)
    })
}

pub(super) fn known_reading(input: &str) -> bool {
    let hira = katakana_to_hiragana(input);
    STANDARD_VOCAB.iter().any(|(reading, _)| *reading == hira)
        || super::typo_variant::lookup_surface(&hira).is_some()
}

fn has_pending_romaji_tail(input: &str) -> bool {
    input
        .chars()
        .last()
        .is_some_and(|c| c.is_ascii_alphabetic() && !"aeiou".contains(c.to_ascii_lowercase()))
}

fn has_floating_ascii(input: &str) -> bool {
    input.chars().any(|c| {
        c.is_ascii_alphabetic() || ('ａ'..='ｚ').contains(&c) || ('Ａ'..='Ｚ').contains(&c)
    })
}

fn is_single_trailing_ascii_only(input: &str) -> bool {
    let mut chars = input.trim().chars();
    let Some(last) = chars.next_back() else {
        return false;
    };
    let is_alpha = |c: char| {
        c.is_ascii_alphabetic() || ('ａ'..='ｚ').contains(&c) || ('Ａ'..='Ｚ').contains(&c)
    };
    is_alpha(last) && !chars.any(is_alpha)
}

fn with_english_catalog<T>(f: impl FnOnce(&shared::english_dictionary::Catalog) -> T) -> T {
    use std::sync::Mutex;
    use std::time::SystemTime;
    static CACHE: Mutex<Option<(Option<SystemTime>, shared::english_dictionary::Catalog)>> =
        Mutex::new(None);
    let path = super::runtime::english_dictionary_path();
    let mtime = std::fs::metadata(&path).and_then(|m| m.modified()).ok();
    let mut guard = CACHE.lock().unwrap_or_else(|e| e.into_inner());
    let needs_reload = match guard.as_ref() {
        None => true,
        Some((cached_mtime, _)) => *cached_mtime != mtime,
    };
    if needs_reload {
        let catalog = mtime
            .and_then(|_| shared::english_dictionary::load(&path))
            .unwrap_or_else(shared::english_dictionary::Catalog::supplement);
        *guard = Some((mtime, catalog));
    }
    f(&guard.as_ref().expect("catalog initialized").1)
}

fn english_catalog_contains(lower: &str) -> bool {
    with_english_catalog(|catalog| catalog.contains(lower))
}

fn english_catalog_canonical(lower: &str) -> Option<String> {
    with_english_catalog(|catalog| catalog.canonical(lower).map(str::to_owned))
}

/// Returns the display form for an English token: preserves explicit user uppercase
/// (e.g. `GitHub`, `API`), otherwise applies canonical casing when known (e.g. `android` -> `Android`).
pub fn english_display_word(raw_slice: &str) -> String {
    if raw_slice.bytes().any(|b| b.is_ascii_uppercase()) {
        return raw_slice.to_owned();
    }
    let lower = raw_slice.to_ascii_lowercase();
    english_catalog_canonical(&lower).unwrap_or_else(|| raw_slice.to_owned())
}

/// Returns true when `raw` is a pure ASCII alphabetic English word (3..=24 chars)
/// present in the shared English dictionary (downloaded 30k catalog, built-in supplement,
/// or promoted English learning store).
pub fn is_english_dictionary_word(raw: &str) -> bool {
    if !(3..=24).contains(&raw.len()) || !raw.bytes().all(|b| b.is_ascii_alphabetic()) {
        return false;
    }
    let lower = raw.to_ascii_lowercase();
    english_catalog_contains(&lower) || super::english_learning::is_promoted_english_word(&lower)
}

/// Evaluates whether an English-dictionary raw key sequence typed in Japanese mode
/// should be promoted to the top conversion candidate based on its Japanese likelihood.
pub fn should_promote_english_candidate(
    raw: &str,
    input: &str,
    likelihood: super::keyboard_hybrid::JapaneseLikelihood,
) -> bool {
    if !(3..=24).contains(&raw.len()) || !raw.bytes().all(|b| b.is_ascii_alphabetic()) {
        return false;
    }
    if super::reading_check::user_dictionary_contains_reading(input) || known_reading(input) {
        return false;
    }
    if has_floating_ascii(input) {
        // Guard 3-letter words whose only floating character is a single trailing consonant
        // (e.g. `and` -> `あんd`, `mat` -> `まt`, `set` -> `せt`) against mid-typing flicker.
        if raw.len() <= 3 && is_single_trailing_ascii_only(input) {
            return false;
        }
        return likelihood.orig_lm_mean_hundredths <= -400
            || likelihood.orig_path_score_tenths <= -300;
    }
    // Pure-kana readings that happen to spell an English word (e.g. `file` -> `ふぃぇ` vs
    // `sushi` -> `すし`, `core` -> `これ`) require >= 4 letters and clearly low Japanese likelihood.
    raw.len() >= 4
        && (likelihood.orig_lm_mean_hundredths <= -555
            || (likelihood.orig_lm_mean_hundredths <= -545
                && likelihood.orig_path_score_tenths <= -130))
}

/// High-value 3-letter technical acronyms allowed as embedded English spans when
/// anchored by a floating ASCII letter (e.g. `gitde`, `apiwotsukau`, `urlwoharu`).
const EMBEDDED_ENGLISH_3_ALLOWLIST: &[&str] = &[
    "api", "app", "aws", "cli", "cpu", "css", "csv", "dns", "env", "gcp", "git", "gpu", "ios",
    "jwt", "llm", "mac", "npm", "pdf", "php", "sdk", "sql", "ssh", "tsv", "url", "usb", "vpn",
    "xml",
];

fn is_embedded_english_word(lower: &str) -> bool {
    if !lower.bytes().all(|b| b.is_ascii_lowercase()) {
        return false;
    }
    if lower.len() == 3 {
        return EMBEDDED_ENGLISH_3_ALLOWLIST.contains(&lower);
    }
    (4..=24).contains(&lower.len())
        && (english_catalog_contains(lower)
            || super::english_learning::is_promoted_english_word(lower))
}

/// Decodes a lowercase ASCII romaji slice into hiragana while recording byte indices
/// of any characters that did not match a valid Japanese romaji syllable.
fn romaji_decode_with_floating(raw_lower: &str) -> (String, Vec<usize>) {
    const RULES: &[(&str, &str)] = &[
        ("xtsu", "っ"),
        ("ltsu", "っ"),
        ("kya", "きゃ"),
        ("kyu", "きゅ"),
        ("kyo", "きょ"),
        ("sya", "しゃ"),
        ("syu", "しゅ"),
        ("syo", "しょ"),
        ("sha", "しゃ"),
        ("shu", "しゅ"),
        ("sho", "しょ"),
        ("shi", "し"),
        ("tya", "ちゃ"),
        ("tyu", "ちゅ"),
        ("tyo", "ちょ"),
        ("cha", "ちゃ"),
        ("chu", "ちゅ"),
        ("cho", "ちょ"),
        ("chi", "ち"),
        ("tsu", "つ"),
        ("tsa", "つぁ"),
        ("tsi", "つぃ"),
        ("tse", "つぇ"),
        ("tso", "つぉ"),
        ("tha", "てゃ"),
        ("thi", "てぃ"),
        ("thu", "てゅ"),
        ("the", "てぇ"),
        ("tho", "てょ"),
        ("dha", "でゃ"),
        ("dhi", "でぃ"),
        ("dhu", "でゅ"),
        ("dhe", "でぇ"),
        ("dho", "でょ"),
        ("nya", "にゃ"),
        ("nyu", "にゅ"),
        ("nyo", "にょ"),
        ("hya", "ひゃ"),
        ("hyu", "ひゅ"),
        ("hyo", "ひょ"),
        ("mya", "みゃ"),
        ("myu", "みゅ"),
        ("myo", "みょ"),
        ("rya", "りゃ"),
        ("ryu", "りゅ"),
        ("ryo", "りょ"),
        ("gya", "ぎゃ"),
        ("gyu", "ぎゅ"),
        ("gyo", "ぎょ"),
        ("jya", "じゃ"),
        ("jyu", "じゅ"),
        ("jyo", "じょ"),
        ("zya", "じゃ"),
        ("zyu", "じゅ"),
        ("zyo", "じょ"),
        ("bya", "びゃ"),
        ("byu", "びゅ"),
        ("byo", "びょ"),
        ("pya", "ぴゃ"),
        ("pyu", "ぴゅ"),
        ("pyo", "ぴょ"),
        ("xtu", "っ"),
        ("ltu", "っ"),
        ("xya", "ゃ"),
        ("xyu", "ゅ"),
        ("xyo", "ょ"),
        ("lya", "ゃ"),
        ("lyu", "ゅ"),
        ("lyo", "ょ"),
        ("xwa", "ゎ"),
        ("lwa", "ゎ"),
        ("ja", "じゃ"),
        ("ju", "じゅ"),
        ("jo", "じょ"),
        ("ka", "か"),
        ("ki", "き"),
        ("ku", "く"),
        ("ke", "け"),
        ("ko", "こ"),
        ("sa", "さ"),
        ("si", "し"),
        ("su", "す"),
        ("se", "せ"),
        ("so", "そ"),
        ("ta", "た"),
        ("ti", "ち"),
        ("tu", "つ"),
        ("te", "て"),
        ("to", "と"),
        ("na", "な"),
        ("ni", "に"),
        ("nu", "ぬ"),
        ("ne", "ね"),
        ("no", "の"),
        ("ha", "は"),
        ("hi", "ひ"),
        ("hu", "ふ"),
        ("he", "へ"),
        ("ho", "ほ"),
        ("fu", "ふ"),
        ("fa", "ふぁ"),
        ("fi", "ふぃ"),
        ("fe", "ふぇ"),
        ("fo", "ふぉ"),
        ("ma", "ま"),
        ("mi", "み"),
        ("mu", "む"),
        ("me", "め"),
        ("mo", "も"),
        ("ya", "や"),
        ("yu", "ゆ"),
        ("yo", "よ"),
        ("ra", "ら"),
        ("ri", "り"),
        ("ru", "る"),
        ("re", "れ"),
        ("ro", "ろ"),
        ("wa", "わ"),
        ("wi", "うぃ"),
        ("we", "うぇ"),
        ("wo", "を"),
        ("nn", "ん"),
        ("ga", "が"),
        ("gi", "ぎ"),
        ("gu", "ぐ"),
        ("ge", "げ"),
        ("go", "ご"),
        ("za", "ざ"),
        ("zi", "じ"),
        ("zu", "ず"),
        ("ze", "ぜ"),
        ("zo", "ぞ"),
        ("ji", "じ"),
        ("da", "だ"),
        ("di", "ぢ"),
        ("du", "づ"),
        ("de", "で"),
        ("do", "ど"),
        ("ba", "ば"),
        ("bi", "び"),
        ("bu", "ぶ"),
        ("be", "べ"),
        ("bo", "ぼ"),
        ("pa", "ぱ"),
        ("pi", "ぴ"),
        ("pu", "ぷ"),
        ("pe", "ぺ"),
        ("po", "ぽ"),
        ("va", "ゔぁ"),
        ("vi", "ゔぃ"),
        ("vu", "ゔ"),
        ("ve", "ゔぇ"),
        ("vo", "ゔぉ"),
        ("xa", "ぁ"),
        ("xi", "ぃ"),
        ("xu", "ぅ"),
        ("xe", "ぇ"),
        ("xo", "ぉ"),
        ("la", "ぁ"),
        ("li", "ぃ"),
        ("lu", "ぅ"),
        ("le", "ぇ"),
        ("lo", "ぉ"),
        ("a", "あ"),
        ("i", "い"),
        ("u", "う"),
        ("e", "え"),
        ("o", "お"),
        ("-", "ー"),
    ];

    let bytes = raw_lower.as_bytes();
    let n = bytes.len();
    let mut out = String::with_capacity(n * 2);
    let mut floating = Vec::new();
    let mut i = 0;

    while i < n {
        if i + 1 < n
            && bytes[i] == bytes[i + 1]
            && bytes[i].is_ascii_lowercase()
            && !matches!(bytes[i], b'a' | b'i' | b'u' | b'e' | b'o' | b'n')
        {
            out.push('っ');
            i += 1;
            continue;
        }
        if bytes[i] == b'n'
            && (i + 1 == n
                || !matches!(bytes[i + 1], b'a' | b'i' | b'u' | b'e' | b'o' | b'y' | b'n'))
        {
            out.push('ん');
            i += 1;
            continue;
        }
        let mut matched = false;
        let rest = &raw_lower[i..];
        for &(rom, kana) in RULES {
            if rest.starts_with(rom) {
                out.push_str(kana);
                i += rom.len();
                matched = true;
                break;
            }
        }
        if !matched {
            floating.push(i);
            out.push(bytes[i] as char);
            i += 1;
        }
    }
    (out, floating)
}

fn decodes_cleanly_to_kana(raw_lower: &str) -> Option<String> {
    if raw_lower.is_empty() {
        return Some(String::new());
    }
    let (kana, floating) = romaji_decode_with_floating(raw_lower);
    floating.is_empty().then_some(kana)
}

fn ends_with_jp_particle(prefix_lower: &str) -> bool {
    const SUFFIXES: &[&str] = &[
        "kara", "made", "yori", "nado", "dake", "tte", "ha", "ga", "wo", "ni", "de", "to", "mo",
        "no", "he", "ya", "na",
    ];
    SUFFIXES.iter().any(|s| prefix_lower.ends_with(s))
}

fn starts_with_jp_particle_or_verb(suffix_lower: &str) -> bool {
    const PREFIXES: &[&str] = &[
        "shita", "shite", "sita", "site", "suru", "desu", "kara", "made", "yori", "nado", "dake",
        "tte", "de", "ni", "wo", "ha", "ga", "to", "mo", "no", "he", "ya", "ka", "da",
    ];
    PREFIXES.iter().any(|p| suffix_lower.starts_with(p))
}

fn score_english_span(raw_lower: &str, start: usize, end: usize) -> i32 {
    let word = &raw_lower[start..end];
    let mut score = (word.len() as i32) * 4;
    if english_catalog_canonical(word).is_some() {
        score += 10;
    }
    if start == 0 {
        score += 5;
    } else if ends_with_jp_particle(&raw_lower[..start]) {
        score += 30;
    }
    if end == raw_lower.len() {
        score += 5;
    } else {
        let suffix = &raw_lower[end..];
        if starts_with_jp_particle_or_verb(suffix) {
            score += 40;
        }
        let last_b = word.as_bytes()[word.len() - 1];
        let next_b = suffix.as_bytes()[0];
        let last_is_non_n_consonant =
            last_b != b'n' && !matches!(last_b, b'a' | b'i' | b'u' | b'e' | b'o');
        let next_is_vowel = matches!(next_b, b'a' | b'i' | b'u' | b'e' | b'o');
        if last_is_non_n_consonant && next_is_vowel {
            // Strongly discourage splitting a consonant-vowel syllable across EN|JP
            // (e.g. `googled|e` instead of `google|de`, `builds|uru` instead of `build|suru`).
            score -= 35;
        } else if matches!((last_b, next_b), (b's', b'h') | (b'c', b'h'))
            || (last_b == b't' && suffix.starts_with("su"))
        {
            // Strongly discourage splitting digraphs (e.g. `tests|hita` instead of `test|shita`).
            score -= 35;
        }
    }
    score
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MixedSegment {
    Japanese(String),
    English(String),
}

/// Extracts 1 or 2 embedded English word spans anchored by floating ASCII letters
/// inside a mixed Japanese+English romaji composition (e.g. `androidde`,
/// `kyouhaandroidwotsukau`, `googledekensaku`, `githubnipushshita`).
/// Returns `None` when there are no floating ASCII anchors, when the entire input is
/// a single English word, or when any surrounding Japanese segment cannot decode cleanly.
pub fn extract_english_spans(raw: &str) -> Option<Vec<MixedSegment>> {
    extract_english_spans_with_min_score(raw, 45)
}

pub fn extract_english_spans_with_min_score(
    raw: &str,
    min_score: i32,
) -> Option<Vec<MixedSegment>> {
    if !(4..=128).contains(&raw.len()) || !raw.bytes().all(|b| b.is_ascii_alphabetic() || b == b'-')
    {
        return None;
    }
    let raw_lower = raw.to_ascii_lowercase();
    let (_, floating) = romaji_decode_with_floating(&raw_lower);
    if floating.is_empty() {
        return None;
    }
    let first_f = floating[0];
    let last_f = *floating.last().expect("non-empty floating");

    // 1-span search covering all floating anchors.
    let mut best_one: Option<(i32, (usize, usize))> = None;
    let s_min = last_f.saturating_sub(23);
    for s in s_min..=first_f {
        let e_min = (last_f + 1).max(s + 3);
        let e_max = (s + 24).min(raw_lower.len());
        if e_min > e_max {
            continue;
        }
        // Skip whole-string standalone word (handled by standalone path).
        if s == 0 && e_min == raw_lower.len() && e_max == raw_lower.len() {
            continue;
        }
        if decodes_cleanly_to_kana(&raw_lower[..s]).is_none() {
            continue;
        }
        for e in e_min..=e_max {
            if s == 0 && e == raw_lower.len() {
                continue;
            }
            let word = &raw_lower[s..e];
            if !is_embedded_english_word(word) {
                continue;
            }
            if decodes_cleanly_to_kana(&raw_lower[e..]).is_none() {
                continue;
            }
            let score = score_english_span(&raw_lower, s, e);
            if score >= min_score && best_one.is_none_or(|(best_s, _)| score > best_s) {
                best_one = Some((score, (s, e)));
            }
        }
    }

    let chosen_spans: Vec<(usize, usize)> = if let Some((_, span)) = best_one {
        vec![span]
    } else {
        // 2-span search when two distinct English words appear (e.g. `githubnipushshita`).
        let mut best_two: Option<(i32, (usize, usize), (usize, usize))> = None;
        let s1_min = first_f.saturating_sub(23);
        for s1 in s1_min..=first_f {
            if decodes_cleanly_to_kana(&raw_lower[..s1]).is_none() {
                continue;
            }
            let e1_min = (first_f + 1).max(s1 + 3);
            let e1_max = (s1 + 24).min(raw_lower.len());
            for e1 in e1_min..=e1_max {
                if !is_embedded_english_word(&raw_lower[s1..e1]) {
                    continue;
                }
                let Some(&next_f) = floating.iter().find(|&&idx| idx >= e1) else {
                    continue;
                };
                let s2_min = last_f.saturating_sub(23).max(e1);
                if s2_min > next_f {
                    continue;
                }
                let score1 = score_english_span(&raw_lower, s1, e1);
                for s2 in s2_min..=next_f {
                    if decodes_cleanly_to_kana(&raw_lower[e1..s2]).is_none() {
                        continue;
                    }
                    let e2_min = (last_f + 1).max(s2 + 3);
                    let e2_max = (s2 + 24).min(raw_lower.len());
                    for e2 in e2_min..=e2_max {
                        if !is_embedded_english_word(&raw_lower[s2..e2]) {
                            continue;
                        }
                        if decodes_cleanly_to_kana(&raw_lower[e2..]).is_none() {
                            continue;
                        }
                        let score2 = score_english_span(&raw_lower, s2, e2);
                        let total = score1 + score2;
                        if score1 >= min_score
                            && score2 >= min_score
                            && best_two.is_none_or(|(best_s, _, _)| total > best_s)
                        {
                            best_two = Some((total, (s1, e1), (s2, e2)));
                        }
                    }
                }
            }
        }
        let (_, sp1, sp2) = best_two?;
        vec![sp1, sp2]
    };

    let mut segments = Vec::with_capacity(chosen_spans.len() * 2 + 1);
    let mut cursor = 0;
    for (s, e) in chosen_spans {
        if s > cursor {
            let kana = decodes_cleanly_to_kana(&raw_lower[cursor..s])?;
            if !kana.is_empty() {
                segments.push(MixedSegment::Japanese(kana));
            }
        }
        segments.push(MixedSegment::English(english_display_word(&raw[s..e])));
        cursor = e;
    }
    if cursor < raw_lower.len() {
        let kana = decodes_cleanly_to_kana(&raw_lower[cursor..])?;
        if !kana.is_empty() {
            segments.push(MixedSegment::Japanese(kana));
        }
    }
    (!segments.is_empty()).then_some(segments)
}

fn is_plain_kana_particle_or_aux(kana: &str) -> bool {
    const PLAIN: &[&str] = &[
        "は",
        "が",
        "を",
        "に",
        "で",
        "と",
        "も",
        "へ",
        "の",
        "や",
        "か",
        "ね",
        "よ",
        "さ",
        "わ",
        "ぞ",
        "ぜ",
        "な",
        "から",
        "まで",
        "より",
        "など",
        "だけ",
        "って",
        "です",
        "ます",
        "した",
        "して",
        "する",
        "せず",
        "され",
        "でき",
        "ない",
        "でした",
        "ました",
        "ている",
        "ていた",
        "ています",
        "けど",
        "けれど",
        "ので",
        "のに",
        "とか",
        "なら",
        "じゃ",
        "では",
        "には",
        "とは",
        "でも",
        "にも",
        "への",
        "での",
        "からの",
        "までの",
    ];
    PLAIN.contains(&kana)
}

/// Returns up to `limit` frequency-ranked English completions / inflections
/// (nouns, past tense, progressives, etc.) for `raw_stem`, applying canonical casing.
pub fn english_completions_for_stem(raw_stem: &str, limit: usize) -> Vec<String> {
    if limit == 0
        || !(3..=24).contains(&raw_stem.len())
        || !raw_stem.bytes().all(|b| b.is_ascii_alphabetic())
    {
        return Vec::new();
    }
    let lower = raw_stem.to_ascii_lowercase();
    let preserve_prefix_case = raw_stem.bytes().any(|b| b.is_ascii_uppercase());
    let format_completion = |w: &str| -> String {
        if let Some(canon) = english_catalog_canonical(w) {
            return canon;
        }
        if preserve_prefix_case && w.len() >= raw_stem.len() && w.starts_with(&lower) {
            return format!("{raw_stem}{}", &w[raw_stem.len()..]);
        }
        w.to_owned()
    };
    let mut out = Vec::with_capacity(limit);
    let mut seen = std::collections::HashSet::new();
    seen.insert(lower.clone());

    for cand in
        super::english_learning::suggest_english(&lower, limit, super::runtime::read_learning())
    {
        let key = cand.text.to_ascii_lowercase();
        if key.len() >= 3 && seen.insert(key) {
            out.push(cand.text);
            if out.len() >= limit {
                return out;
            }
        }
    }

    let raw_best: Vec<String> = with_english_catalog(|catalog| {
        catalog
            .prefix_best(&lower, limit * 3)
            .into_iter()
            .map(str::to_owned)
            .collect()
    });
    for word in raw_best {
        let key = word.to_ascii_lowercase();
        if key.len() >= 3 && seen.insert(key) {
            out.push(format_completion(&word));
            if out.len() >= limit {
                break;
            }
        }
    }
    out
}

fn floating_ascii_count(input: &str) -> usize {
    input
        .chars()
        .filter(|c| {
            c.is_ascii_alphabetic() || ('ａ'..='ｚ').contains(c) || ('Ａ'..='Ｚ').contains(c)
        })
        .count()
}

fn allow_tier2_english_word(raw: &str) -> bool {
    if raw.len() >= 4 {
        return true;
    }
    if raw.len() == 3 {
        let lower = raw.to_ascii_lowercase();
        return english_catalog_canonical(&lower).is_some()
            || EMBEDDED_ENGLISH_3_ALLOWLIST.contains(&lower.as_str());
    }
    false
}

/// Evaluates standalone English word or in-progress English prefix.
/// Returns `Some((primary, secondary))`:
/// - Tier 1: `primary = Some(word)`, `secondary = completions` (rank 2+)
/// - Tier 2: `primary = None`, `secondary = vec![word]` (rank 3+)
fn suggest_standalone_english_candidate(
    context: &str,
    reading: &str,
    baseline: &str,
    raw: &str,
    touch_hints: &str,
    input_mode: &str,
    config: &AiAssistConfig,
) -> Option<(Option<String>, Vec<String>)> {
    if !config.enabled || !config.english_fallback_enabled || config.engine != "embedded" {
        return None;
    }
    if !(3..=24).contains(&raw.len()) || !raw.bytes().all(|b| b.is_ascii_alphabetic()) {
        return None;
    }
    if super::reading_check::user_dictionary_contains_reading(reading) || known_reading(reading) {
        return None;
    }

    if is_english_dictionary_word(raw) {
        let display = english_display_word(raw);
        if baseline.eq_ignore_ascii_case(&display) {
            return None;
        }
        let has_float = has_floating_ascii(reading);
        if has_float && raw.len() <= 3 && is_single_trailing_ascii_only(reading) {
            return None;
        }
        let tier1 = if let Some(likelihood) = super::keyboard_hybrid::repair_response_with_hints(
            context,
            reading,
            raw,
            touch_hints,
            input_mode,
            false,
            true,
        )
        .and_then(|response| response.japanese_likelihood)
        {
            should_promote_english_candidate(raw, reading, likelihood)
        } else {
            has_float
                && (raw.len() >= 6 || (raw.len() >= 4 && !is_single_trailing_ascii_only(reading)))
        };

        if tier1 {
            let completions = english_completions_for_stem(raw, 3);
            return Some((Some(display), completions));
        }
        if allow_tier2_english_word(raw) && !(has_float && is_single_trailing_ascii_only(reading)) {
            return Some((None, vec![display]));
        }
        return None;
    }

    None
}

fn suggest_standalone_english_prefix_candidate(
    reading: &str,
    baseline: &str,
    raw: &str,
    config: &AiAssistConfig,
) -> Option<(Option<String>, Vec<String>)> {
    if !config.enabled || !config.english_fallback_enabled || config.engine != "embedded" {
        return None;
    }
    if !(4..=24).contains(&raw.len()) || !raw.bytes().all(|b| b.is_ascii_alphabetic()) {
        return None;
    }
    if is_english_dictionary_word(raw) {
        return None;
    }
    if super::reading_check::user_dictionary_contains_reading(reading) || known_reading(reading) {
        return None;
    }
    let float_cnt = floating_ascii_count(reading);
    if (raw.len() >= 5 && float_cnt >= 1 && !is_single_trailing_ascii_only(reading))
        || (raw.len() == 4 && float_cnt >= 2)
    {
        let mut completions = english_completions_for_stem(raw, 4);
        if !completions.is_empty() {
            let primary = completions.remove(0);
            if !baseline.eq_ignore_ascii_case(&primary) {
                return Some((Some(primary), completions));
            }
        }
    }
    None
}

fn assemble_mixed_segments(
    context: &str,
    segments: &[MixedSegment],
    config: &AiAssistConfig,
) -> String {
    let mut assembled = String::with_capacity(64);
    let mut running_context = context.to_owned();
    for seg in segments {
        match seg {
            MixedSegment::English(word) => {
                assembled.push_str(word);
                running_context.push_str(word);
            }
            MixedSegment::Japanese(kana) => {
                let converted = if is_plain_kana_particle_or_aux(kana) {
                    kana.clone()
                } else {
                    infer(&running_context, kana, config).unwrap_or_else(|| kana.clone())
                };
                assembled.push_str(&converted);
                running_context.push_str(&converted);
            }
        }
    }
    assembled
}

fn suggest_mixed_english_candidate(
    context: &str,
    reading: &str,
    baseline: &str,
    raw: &str,
    min_score: i32,
    tier1: bool,
    config: &AiAssistConfig,
) -> Option<(Option<String>, Vec<String>)> {
    if !config.enabled
        || !config.english_fallback_enabled
        || config.engine != "embedded"
        || !has_floating_ascii(reading)
    {
        return None;
    }
    if super::reading_check::user_dictionary_contains_reading(reading) || known_reading(reading) {
        return None;
    }
    let segments = extract_english_spans_with_min_score(raw, min_score)?;
    let assembled = assemble_mixed_segments(context, &segments, config);
    if assembled.is_empty() || assembled == baseline || assembled == reading {
        return None;
    }
    if !tier1 {
        return Some((None, vec![assembled]));
    }
    let mut secondary = Vec::new();
    if let Some(MixedSegment::English(last_en)) = segments.last() {
        let prefix_len = assembled.len().saturating_sub(last_en.len());
        let jp_prefix = &assembled[..prefix_len];
        for comp in english_completions_for_stem(last_en, 3) {
            let full = format!("{jp_prefix}{comp}");
            if full != assembled && full != baseline {
                secondary.push(full);
            }
        }
    }
    Some((Some(assembled), secondary))
}

/// True when `cand` appends one or more untyped trailing characters after the
/// end of `orig` (either as a pure suffix extension like `いちま` -> `いちまい`,
/// or alongside an earlier edit like `あんAをさいよ` -> `あなをさいよう`).
/// Auto-applying such completions mid-typing causes duplicate characters when
/// the user types the intended next key.
fn appends_at_tail(orig: &str, cand: &str) -> bool {
    if orig.is_empty() || cand.is_empty() {
        return false;
    }
    if cand.len() > orig.len() && cand.starts_with(orig) {
        return true;
    }
    let orig_chars: Vec<char> = orig.chars().collect();
    let cand_chars: Vec<char> = cand.chars().collect();
    let Some(&orig_last) = orig_chars.last() else {
        return false;
    };
    let full_dist = super::damerau_levenshtein_distance(orig, cand);
    let max_trim = cand_chars.len().saturating_sub(1).min(3);
    for k in 1..=max_trim {
        let trimmed_chars = &cand_chars[..cand_chars.len() - k];
        if trimmed_chars.last() == Some(&orig_last) {
            let trimmed: String = trimmed_chars.iter().collect();
            if super::damerau_levenshtein_distance(orig, &trimmed) < full_dist {
                return true;
            }
        }
    }
    false
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AutoRefinementContext<'a> {
    pub origin_reading: &'a str,
    pub origin_raw: &'a str,
    pub origin_touch_hints: &'a str,
    pub applied_prefix: &'a str,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CorrectionOutcome {
    None,
    RevertToOrigin,
    Suggestion {
        suggestion: TypoSuggestion,
        auto_apply: bool,
        channel_backed: bool,
    },
    /// English word or mixed Japanese+English candidate typed in Japanese mode.
    /// - Tier 1 (`primary: Some(text)`): promoted to index 0, with `secondary` completions at rank 2+.
    /// - Tier 2 (`primary: None`): inserted into conversion candidates at rank 3+ without stealing rank 1.
    EnglishCandidate {
        primary: Option<String>,
        secondary: Vec<String>,
    },
}

fn trailing_phrase<'a>(input: &'a str, baseline: &'a str) -> Option<(&'a str, &'a str)> {
    if input.chars().count() <= MAX_INPUT {
        return Some(("", input));
    }
    // For long compositions, align an actual punctuation boundary in the normal
    // conversion. Its already-converted prefix must not be reconstructed as kana.
    let boundary = |c: char| matches!(c, '。' | '、' | '！' | '？' | '!' | '?' | '\n');
    let (input_pos, separator) = input.char_indices().rfind(|(_, c)| boundary(*c))?;
    let (surface_pos, surface_separator) = baseline.char_indices().rfind(|(_, c)| boundary(*c))?;
    if separator != surface_separator
        || input.chars().filter(|c| boundary(*c)).count()
            != baseline.chars().filter(|c| boundary(*c)).count()
    {
        return None;
    }
    let target = &input[input_pos + separator.len_utf8()..];
    (target.chars().count() <= MAX_INPUT).then_some((
        &baseline[..surface_pos + surface_separator.len_utf8()],
        target,
    ))
}

pub fn suggest_composition(
    context: &str,
    input: &str,
    baseline: &str,
    config: &AiAssistConfig,
) -> Option<TypoSuggestion> {
    suggest_composition_with_input_hints(context, input, baseline, "", "", "", config)
}

/// Like [`suggest_composition`], forwarding raw ASCII romaji, per-position touch hints,
/// and keyboard input mode (`""` / `"qwerty"` / `"flick"`). Raw/touch hints apply only
/// when the whole composition is repaired without splitting a protected prefix.
pub fn suggest_composition_with_input_hints(
    context: &str,
    input: &str,
    baseline: &str,
    raw: &str,
    touch_hints: &str,
    input_mode: &str,
    config: &AiAssistConfig,
) -> Option<TypoSuggestion> {
    suggest_composition_with_channel(
        context,
        input,
        baseline,
        raw,
        touch_hints,
        input_mode,
        config,
        true,
    )
}

/// Fallback used after `keyboard_hybrid::suggest` already ran channel repair and
/// returned `Some(None)`: evaluates learned/dictionary/floating-consonant and
/// deterministic heuristics without running `keyboard_hybrid::repair_readings` twice.
pub fn suggest_composition_heuristic(
    context: &str,
    input: &str,
    baseline: &str,
    config: &AiAssistConfig,
) -> Option<TypoSuggestion> {
    suggest_composition_with_channel(context, input, baseline, "", "", "", config, false)
}

/// Unified composition typo-correction entry point shared by Windows and Android.
/// Routes both initial composition checks and post-apply auto-refinement through
/// one implementation so both platforms evaluate identical evidence and gates.
#[allow(clippy::too_many_arguments)]
pub fn suggest_composition_outcome(
    context: &str,
    reading: &str,
    baseline: &str,
    raw: &str,
    touch_hints: &str,
    input_mode: &str,
    refinement: Option<AutoRefinementContext<'_>>,
    strength: AutoTypoCorrectionStrength,
    config: &AiAssistConfig,
) -> CorrectionOutcome {
    if !config.enabled {
        return CorrectionOutcome::None;
    }
    if let Some(refinement) = refinement {
        return suggest_auto_refinement(
            context,
            reading,
            baseline,
            raw,
            touch_hints,
            input_mode,
            &refinement,
            strength,
            config,
        );
    }
    let standalone = suggest_standalone_english_candidate(
        context,
        reading,
        baseline,
        raw,
        touch_hints,
        input_mode,
        config,
    );
    if let Some((Some(primary), secondary)) = standalone {
        return CorrectionOutcome::EnglishCandidate {
            primary: Some(primary),
            secondary,
        };
    }
    if let Some((Some(primary), secondary)) =
        suggest_mixed_english_candidate(context, reading, baseline, raw, 45, true, config)
    {
        return CorrectionOutcome::EnglishCandidate {
            primary: Some(primary),
            secondary,
        };
    }
    if let Some((Some(primary), secondary)) =
        suggest_standalone_english_prefix_candidate(reading, baseline, raw, config)
    {
        return CorrectionOutcome::EnglishCandidate {
            primary: Some(primary),
            secondary,
        };
    }
    // When the reading ends in an incomplete romaji consonant (e.g. `かんg`),
    // never run ordinary Japanese typo correction; only Tier 2 English may apply.
    if has_pending_romaji_tail(reading) {
        if let Some((None, secondary)) = standalone {
            if !secondary.is_empty() {
                return CorrectionOutcome::EnglishCandidate {
                    primary: None,
                    secondary,
                };
            }
        }
        if let Some((None, secondary)) =
            suggest_mixed_english_candidate(context, reading, baseline, raw, 25, false, config)
        {
            if !secondary.is_empty() {
                return CorrectionOutcome::EnglishCandidate {
                    primary: None,
                    secondary,
                };
            }
        }
        return CorrectionOutcome::None;
    }
    let ordinary = suggest_composition_with_input_hints(
        context,
        reading,
        baseline,
        raw,
        touch_hints,
        input_mode,
        config,
    )
    .or_else(|| suggest_composition_heuristic(context, reading, baseline, config))
    .filter(|s| s.surface != baseline && s.surface != reading);
    if ordinary.is_none() {
        if let Some((None, secondary)) = standalone {
            if !secondary.is_empty() {
                return CorrectionOutcome::EnglishCandidate {
                    primary: None,
                    secondary,
                };
            }
        }
        if let Some((None, secondary)) =
            suggest_mixed_english_candidate(context, reading, baseline, raw, 25, false, config)
        {
            if !secondary.is_empty() {
                return CorrectionOutcome::EnglishCandidate {
                    primary: None,
                    secondary,
                };
            }
        }
        return CorrectionOutcome::None;
    }
    let suggestion = ordinary.expect("checked is_some");
    let channel_backed = suggestion.channel_confidence.is_some();
    let auto_apply = can_auto_apply_composition_suggestion_with_strength(
        reading,
        baseline,
        &suggestion,
        strength,
    );
    CorrectionOutcome::Suggestion {
        suggestion,
        auto_apply,
        channel_backed,
    }
}

#[cfg(windows)]
pub fn suggest_windows_composition(
    context: &str,
    input: &str,
    baseline: &str,
    raw: &str,
    config: &AiAssistConfig,
) -> (Option<TypoSuggestion>, bool) {
    match suggest_composition_outcome(
        context,
        input,
        baseline,
        raw,
        "",
        "",
        None,
        AutoTypoCorrectionStrength::Standard,
        config,
    ) {
        CorrectionOutcome::Suggestion {
            suggestion,
            channel_backed,
            ..
        } => (Some(suggestion), channel_backed),
        _ => (None, false),
    }
}

fn suggest_composition_with_channel(
    context: &str,
    input: &str,
    baseline: &str,
    raw: &str,
    touch_hints: &str,
    input_mode: &str,
    config: &AiAssistConfig,
    allow_channel_repair: bool,
) -> Option<TypoSuggestion> {
    let (prefix, target) = trailing_phrase(input, baseline)?;
    let (scoped_raw, scoped_touch) = if prefix.is_empty() {
        (raw, touch_hints)
    } else {
        ("", "")
    };
    let mut result = suggest_with_channel_and_hints(
        &format!("{context}{prefix}"),
        target,
        scoped_raw,
        scoped_touch,
        input_mode,
        config,
        allow_channel_repair,
    )?;
    if super::reading_check::has_same_reading(&result.surface, target) {
        return None;
    }
    if !result.learned
        && explicit_typo_surface(target) != Some(result.surface.as_str())
        && !supported_reading_change(target, &result.surface)
    {
        return None;
    }
    result.surface.insert_str(0, prefix);
    Some(result)
}

pub fn can_auto_apply_composition(input: &str, baseline: &str, surface: &str) -> bool {
    trailing_phrase(input, baseline).is_some_and(|(prefix, target)| {
        surface
            .strip_prefix(prefix)
            .is_some_and(|s| can_auto_apply(target, s))
    })
}

pub fn can_auto_apply_composition_suggestion(
    input: &str,
    baseline: &str,
    suggestion: &TypoSuggestion,
) -> bool {
    can_auto_apply_composition_suggestion_with_strength(
        input,
        baseline,
        suggestion,
        AutoTypoCorrectionStrength::Standard,
    )
}

pub fn can_auto_apply_composition_suggestion_with_strength(
    input: &str,
    baseline: &str,
    suggestion: &TypoSuggestion,
    strength: AutoTypoCorrectionStrength,
) -> bool {
    if !strength.is_enabled() {
        return false;
    }
    trailing_phrase(input, baseline).is_some_and(|(prefix, target)| {
        suggestion.surface.strip_prefix(prefix).is_some_and(|s| {
            can_auto_apply_inner(target, s, suggestion.channel_confidence, strength)
        })
    })
}

fn normalize_ascii_digit(ch: char) -> Option<char> {
    match ch {
        '0'..='9' => Some(ch),
        '０'..='９' => char::from_u32(ch as u32 - 0xFEE0),
        _ => None,
    }
}

/// Replaces contiguous ASCII/fullwidth digit runs with `"nam"` and returns ASCII digit runs.
pub fn mask_digits_with_nam(text: &str) -> (String, Vec<String>) {
    let mut masked = String::with_capacity(text.len());
    let mut digits = Vec::new();
    let mut current = String::new();
    for ch in text.chars() {
        if let Some(ascii) = normalize_ascii_digit(ch) {
            current.push(ascii);
        } else {
            if !current.is_empty() {
                digits.push(std::mem::take(&mut current));
                masked.push_str("nam");
            }
            masked.push(ch);
        }
    }
    if !current.is_empty() {
        digits.push(current);
        masked.push_str("nam");
    }
    (masked, digits)
}

/// Restores `"nam"` placeholders left-to-right, preserving lowercase English words such as `"name"`.
pub fn restore_nam_digits(surface: &str, digits: &[String]) -> String {
    if digits.is_empty() || !surface.contains("nam") {
        return surface.to_string();
    }
    let replace_pass = |input: &str, start_idx: usize, fallback: bool| -> (String, usize) {
        let mut out = String::with_capacity(input.len());
        let mut rest = input;
        let mut digit_idx = start_idx;
        while digit_idx < digits.len() {
            let Some(pos) = rest.find("nam") else {
                break;
            };
            out.push_str(&rest[..pos]);
            let after = &rest[pos + 3..];
            let keep_literal = if !fallback {
                matches!(after.chars().next(), Some('a'..='w' | 'y'..='z'))
            } else {
                let prev_is_lower = out
                    .chars()
                    .next_back()
                    .is_some_and(|c| c.is_ascii_lowercase());
                let is_english_stem = after.starts_with('e')
                    || (after.starts_with("ing")
                        && after
                            .as_bytes()
                            .get(3)
                            .is_none_or(|b| !b.is_ascii_lowercase()));
                prev_is_lower || is_english_stem
            };
            if keep_literal {
                out.push_str("nam");
            } else {
                out.push_str(&digits[digit_idx]);
                digit_idx += 1;
            }
            rest = after;
        }
        out.push_str(rest);
        (out, digit_idx)
    };

    let (first_pass, consumed) = replace_pass(surface, 0, false);
    if consumed < digits.len() && first_pass.contains("nam") {
        return replace_pass(&first_pass, consumed, true).0;
    }
    first_pass
}

pub fn payload(context: &str, input: &str) -> Option<Value> {
    let count = input.chars().count();
    if !(2..=MAX_INPUT).contains(&count)
        || input
            .chars()
            .any(|c| c.is_control() || ('\u{EE00}'..='\u{EE02}').contains(&c))
    {
        return None;
    }
    // Bound left context independently. Never cut the composing input at an arbitrary character.
    let context: String = context
        .chars()
        .filter(|c| !('\u{EE00}'..='\u{EE02}').contains(c))
        .map(|c| if c == ' ' { '\u{3000}' } else { c })
        .rev()
        .take(512)
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
        .collect();
    let (masked_context, _) = mask_digits_with_nam(&context);
    let target = to_katakana(input);
    let (masked_target, _) = mask_digits_with_nam(&target);
    let prompt = if masked_context.is_empty() {
        format!("\u{EE00}{masked_target}\u{EE01}")
    } else {
        format!("\u{EE02}{masked_context}\u{EE00}{masked_target}\u{EE01}")
    };
    Some(json!({
        "prompt": prompt,
        "n_predict": (count * 3 + 16).clamp(32, 384),
        "temperature": 0.0,
        "cache_prompt": true,
        "id_slot": 0,
        "stop": ["</s>", "<s>", "\n", "\r", "\u{EE00}", "\u{EE01}", "\u{EE02}"]
    }))
}

pub fn completed_surface(response: &Value, input: &str, budget: u64) -> Option<String> {
    if response.get("truncated").and_then(Value::as_bool) == Some(true)
        || response.get("stopped_limit").and_then(Value::as_bool) == Some(true)
        || response.get("stop_type").and_then(Value::as_str) == Some("limit")
        || (response
            .get("tokens_predicted")
            .and_then(Value::as_u64)
            .is_some_and(|n| n >= budget)
            && response.get("stopped_eos").and_then(Value::as_bool) != Some(true))
    {
        return None;
    }
    let raw_surface = response.get("content")?.as_str()?.trim();
    let (_, input_digits) = mask_digits_with_nam(input);
    let surface = restore_nam_digits(raw_surface, &input_digits);
    (!surface.is_empty()
        && surface.chars().count() <= input.chars().count() * 3 + 16
        && !surface
            .chars()
            .any(|c| c.is_control() || ('\u{EE00}'..='\u{EE02}').contains(&c)))
    .then_some(surface)
}

#[allow(dead_code)]
fn infer(context: &str, input: &str, config: &AiAssistConfig) -> Option<String> {
    if !config.enabled || config.corrector_port < 1024 {
        return None;
    }
    let payload = payload(context, input)?;
    let key = (
        config.engine.clone(),
        config.corrector_port,
        context.into(),
        input.into(),
        runtime::backend_revision(),
    );
    if let Some(surface) = CACHE
        .lock()
        .ok()?
        .iter()
        .find(|(k, _)| k == &key)
        .map(|(_, s)| s.clone())
    {
        return Some(surface);
    }
    let response = simple_http_post(config.corrector_port, "/completion", &payload, 450)?;
    let surface = completed_surface(&response, input, payload["n_predict"].as_u64()?)?;
    if let Ok(mut cache) = CACHE.lock() {
        cache.push_front((key, surface.clone()));
        cache.truncate(32);
    }
    Some(surface)
}

/// Candidate readings come from dictionary/channel repair, then the main conversion
/// model (or lookup fallback) produces the final surface. Raw unrepaired input is
/// never sent to a separate seq2seq corrector model.
pub fn suggest(context: &str, input: &str, config: &AiAssistConfig) -> Option<TypoSuggestion> {
    suggest_with_channel_and_hints(context, input, "", "", "", config, true)
}

fn suggest_with_channel_and_hints(
    context: &str,
    input: &str,
    raw: &str,
    touch_hints: &str,
    input_mode: &str,
    config: &AiAssistConfig,
    allow_channel_repair: bool,
) -> Option<TypoSuggestion> {
    let context = context.replace(' ', "\u{3000}");
    let input = input.trim();
    if !config.enabled || !(2..=MAX_INPUT).contains(&input.chars().count()) {
        return None;
    }
    if super::reading_check::user_dictionary_contains_reading(input) {
        return None;
    }
    if let Some(matched) = lookup_learned_typo(input).filter(|m| m.reading == input) {
        return Some(TypoSuggestion {
            surface: matched.surface.clone(),
            token_reading: input.into(),
            token_surface: matched.surface,
            learned: true,
            channel_confidence: None,
        });
    }
    if known_reading(input) {
        return None;
    }
    if has_pending_romaji_tail(input) {
        return None;
    }
    if let Some(surface) = explicit_typo_surface(input) {
        return Some(TypoSuggestion {
            surface: surface.into(),
            token_reading: input.into(),
            token_surface: surface.into(),
            learned: false,
            channel_confidence: None,
        });
    }
    // Mixed kana/Latin input is repaired by deterministic one-key reconstruction
    // to its hiragana reading; the main converter converts it when applied.
    if let Some(reading) = romaji_decoder::decode_floating_consonant_typo(input) {
        return Some(TypoSuggestion {
            surface: reading.clone(),
            token_reading: input.into(),
            token_surface: reading,
            learned: false,
            channel_confidence: None,
        });
    }
    if allow_channel_repair
        && config.engine == "embedded"
        && config.corrector_port >= 1024
        && runtime::allow_native_worker()
    {
        let wait_for_worker = runtime::wait_for_native_worker();
        let repair_input = if input.chars().any(|c| ('一'..='鿿').contains(&c)) {
            super::reading_check::reading_for_surface(input)
                .map(|r| katakana_to_hiragana(&r))
                .unwrap_or_else(|| input.to_owned())
        } else {
            input.to_owned()
        };
        if let Some(candidate_opt) = super::keyboard_hybrid::repair_candidate_with_hints(
            &context,
            &repair_input,
            raw,
            touch_hints,
            input_mode,
            wait_for_worker,
        ) {
            let candidate = candidate_opt?;
            return (katakana_to_hiragana(&candidate.reading) != katakana_to_hiragana(input))
                .then_some(TypoSuggestion {
                    surface: candidate.reading.clone(),
                    token_reading: input.into(),
                    token_surface: candidate.reading,
                    learned: false,
                    channel_confidence: Some(candidate.confidence),
                });
        }
    }
    heuristic_typo_suggestion(&context, input, config)
}

/// Evaluates whether an active automatic reading-only correction should be
/// refined, silently reverted to unaltered `origin_reading`, confirmed (`None`),
/// or extended with a trailing 2nd typo as subsequent keystrokes add context.
#[allow(clippy::too_many_arguments)]
pub fn suggest_auto_refinement(
    context: &str,
    current_reading: &str,
    baseline: &str,
    current_raw: &str,
    current_touch_hints: &str,
    input_mode: &str,
    refinement: &AutoRefinementContext<'_>,
    strength: AutoTypoCorrectionStrength,
    config: &AiAssistConfig,
) -> CorrectionOutcome {
    if !config.enabled {
        return CorrectionOutcome::None;
    }
    let eval_current_trailing = |allow_channel: bool| -> CorrectionOutcome {
        let Some(suggestion) = suggest_composition_with_channel(
            context,
            current_reading,
            baseline,
            current_raw,
            current_touch_hints,
            input_mode,
            config,
            allow_channel,
        )
        .filter(|s| s.surface != current_reading && s.surface != baseline) else {
            return CorrectionOutcome::None;
        };
        let channel_backed = suggestion.channel_confidence.is_some();
        let auto_apply = can_auto_apply_composition_suggestion_with_strength(
            current_reading,
            baseline,
            &suggestion,
            strength,
        );
        CorrectionOutcome::Suggestion {
            suggestion,
            auto_apply,
            channel_backed,
        }
    };
    let Some(trailing) = current_reading
        .strip_prefix(refinement.applied_prefix)
        .filter(|t| !t.is_empty())
    else {
        return eval_current_trailing(true);
    };
    let origin = refinement.origin_reading.trim();
    let Some(origin_prefix) = origin
        .strip_suffix(trailing)
        .filter(|p| !p.is_empty() && *p != refinement.applied_prefix)
    else {
        return eval_current_trailing(true);
    };
    if has_pending_romaji_tail(current_reading) || has_pending_romaji_tail(origin) {
        return CorrectionOutcome::None;
    }
    if !(2..=MAX_INPUT).contains(&origin.chars().count())
        || !(2..=MAX_INPUT).contains(&current_reading.chars().count())
    {
        return eval_current_trailing(true);
    }

    let context_norm = context.replace(' ', "\u{3000}");
    let curr_hira = katakana_to_hiragana(current_reading);
    let orig_prefix_hira = katakana_to_hiragana(origin_prefix);

    // 1. Learned typos & clean dictionaries on unaltered origin.
    if let Some(matched) = lookup_learned_typo(origin).filter(|m| m.reading == origin) {
        let matched_hira = katakana_to_hiragana(&matched.surface);
        if matched_hira == curr_hira
            || matched.surface == baseline
            || matched_hira.starts_with(&orig_prefix_hira)
        {
            return eval_current_trailing(false);
        }
        if !super::reading_check::has_same_reading(&matched.surface, current_reading) {
            let suggestion = TypoSuggestion {
                surface: matched.surface.clone(),
                token_reading: origin.into(),
                token_surface: matched.surface,
                learned: true,
                channel_confidence: None,
            };
            let auto_apply = can_auto_apply_composition_suggestion_with_strength(
                origin,
                baseline,
                &suggestion,
                strength,
            );
            return CorrectionOutcome::Suggestion {
                suggestion,
                auto_apply,
                channel_backed: false,
            };
        }
        return CorrectionOutcome::None;
    }
    if super::reading_check::user_dictionary_contains_reading(origin) || known_reading(origin) {
        return if strength.is_enabled() {
            CorrectionOutcome::RevertToOrigin
        } else {
            CorrectionOutcome::None
        };
    }

    // 2. Deterministic explicit table / floating-consonant repair on unaltered origin.
    let deterministic_candidate = explicit_typo_surface(origin)
        .map(|s| (s.to_owned(), true))
        .or_else(|| romaji_decoder::decode_floating_consonant_typo(origin).map(|s| (s, false)));
    if let Some((cand, is_explicit_table)) = deterministic_candidate {
        let cand_hira = katakana_to_hiragana(&cand);
        if cand_hira == curr_hira || cand == baseline || cand_hira.starts_with(&orig_prefix_hira) {
            return eval_current_trailing(true);
        }
        if !super::reading_check::has_same_reading(&cand, current_reading)
            && (is_explicit_table || supported_reading_change(origin, &cand))
        {
            let suggestion = TypoSuggestion {
                surface: cand.clone(),
                token_reading: origin.into(),
                token_surface: cand,
                learned: false,
                channel_confidence: None,
            };
            let auto_apply = can_auto_apply_composition_suggestion_with_strength(
                origin,
                baseline,
                &suggestion,
                strength,
            );
            return CorrectionOutcome::Suggestion {
                suggestion,
                auto_apply,
                channel_backed: false,
            };
        }
        return CorrectionOutcome::None;
    }

    // 3. Single native channel evaluation on unaltered origin + raw/touch evidence.
    if config.engine == "embedded"
        && config.corrector_port >= 1024
        && runtime::allow_native_worker()
    {
        let wait_for_worker = runtime::wait_for_native_worker();
        match super::keyboard_hybrid::repair_candidate_with_hints(
            &context_norm,
            origin,
            refinement.origin_raw,
            refinement.origin_touch_hints,
            input_mode,
            wait_for_worker,
        ) {
            None => return CorrectionOutcome::None,
            Some(None) => {
                if strength.is_enabled()
                    && !has_floating_ascii(origin)
                    && origin.chars().count() <= 24
                    && trailing.chars().count() >= 2
                    && explicit_typo_surface(origin).is_none()
                {
                    return CorrectionOutcome::RevertToOrigin;
                }
                return CorrectionOutcome::None;
            }
            Some(Some(candidate)) => {
                let cand_hira = katakana_to_hiragana(&candidate.reading);
                if cand_hira == curr_hira {
                    let trailing_hint = has_floating_ascii(trailing)
                        || candidate.alt_reading.as_deref().is_some_and(|alt| {
                            katakana_to_hiragana(alt).starts_with(&orig_prefix_hira)
                        });
                    return eval_current_trailing(trailing_hint);
                }
                if let Some(trailing_cand) = cand_hira.strip_prefix(&orig_prefix_hira) {
                    let trailing_res = eval_current_trailing(true);
                    if trailing_res != CorrectionOutcome::None {
                        return trailing_res;
                    }
                    let recombined = format!("{}{trailing_cand}", refinement.applied_prefix);
                    if !trailing_cand.is_empty()
                        && recombined != curr_hira
                        && recombined != baseline
                        && !super::reading_check::has_same_reading(&recombined, current_reading)
                        && supported_reading_change(current_reading, &recombined)
                    {
                        let suggestion = TypoSuggestion {
                            surface: recombined.clone(),
                            token_reading: current_reading.into(),
                            token_surface: recombined,
                            learned: false,
                            channel_confidence: Some(candidate.confidence),
                        };
                        return CorrectionOutcome::Suggestion {
                            suggestion,
                            auto_apply: false,
                            channel_backed: true,
                        };
                    }
                    return CorrectionOutcome::None;
                }
                if candidate.reading != baseline
                    && !super::reading_check::has_same_reading(&candidate.reading, current_reading)
                    && supported_reading_change(origin, &candidate.reading)
                {
                    let suggestion = TypoSuggestion {
                        surface: candidate.reading.clone(),
                        token_reading: origin.into(),
                        token_surface: candidate.reading,
                        learned: false,
                        channel_confidence: Some(candidate.confidence),
                    };
                    let auto_apply = can_auto_apply_channel_repair_with_strength(
                        origin,
                        &suggestion.surface,
                        candidate.confidence,
                        strength,
                    );
                    return CorrectionOutcome::Suggestion {
                        suggestion,
                        auto_apply,
                        channel_backed: true,
                    };
                }
                return CorrectionOutcome::None;
            }
        }
    }

    eval_current_trailing(false)
}

/// Plan C / B / A auto-apply policy for native channel repairs:
/// - `Conservative` (Plan C): non-tail `>= 70.0`, tail `>= 95.0`, floating ASCII `>= 55.0`,
///   `alt_reading` `>= 100.0` with `clear_lead`, `lm_delta >= 8.0` (`>= 12.0` when `orig_min_tok_lp > -6.5`),
///   `lm_mean_delta >= 0.50`
/// - `Standard` (Plan B): non-tail `>= 65.0`, tail `>= 90.0`, floating ASCII `>= 55.0`,
///   `alt_reading` `>= 95.0` with `clear_lead`, `lm_delta >= 7.5`, `lm_mean_delta >= 0.50`
/// - `Aggressive` (Plan A): non-tail `>= 55.0`, tail `>= 80.0`, floating ASCII `>= 55.0`,
///   no `alt_reading` gate, `lm_delta >= 5.5`, `lm_mean_delta >= 0.40`
pub fn can_auto_apply_channel_repair(
    input: &str,
    reading: &str,
    confidence: super::ChannelConfidence,
) -> bool {
    can_auto_apply_channel_repair_with_strength(
        input,
        reading,
        confidence,
        AutoTypoCorrectionStrength::Standard,
    )
}

pub fn can_auto_apply_channel_repair_with_strength(
    input: &str,
    reading: &str,
    confidence: super::ChannelConfidence,
    strength: AutoTypoCorrectionStrength,
) -> bool {
    if !strength.is_enabled() {
        return false;
    }
    if super::learning::is_auto_apply_suppressed(input, reading) {
        return false;
    }
    if super::reading_check::user_dictionary_contains_reading(input) || known_reading(input) {
        return false;
    }
    if has_pending_romaji_tail(input) {
        return false;
    }
    let orig_hira = katakana_to_hiragana(input.trim());
    let cand_hira = katakana_to_hiragana(reading.trim());
    if orig_hira.is_empty()
        || cand_hira.is_empty()
        || orig_hira == cand_hira
        || !supported_reading_change(input, reading)
    {
        return false;
    }
    // Never auto-apply repairs that append untyped characters at the tail:
    // the user may still be typing those characters, which causes duplicates.
    if appends_at_tail(&orig_hira, &cand_hira) {
        return false;
    }
    let has_floating_ascii = has_floating_ascii(input);
    // Removing the unmatched key can give several repairs a large gain over
    // the same malformed input. A large gain does not resolve that ambiguity.
    if has_floating_ascii && confidence.has_alt_reading && !confidence.clear_lead {
        return false;
    }
    let touches_tail = orig_hira.chars().last() != cand_hira.chars().last();
    let (non_tail_min, tail_min, alt_min, lm_delta_min, lm_mean_delta_min, require_clear_lead) =
        match strength {
            AutoTypoCorrectionStrength::Off => return false,
            AutoTypoCorrectionStrength::Conservative => (700, 950, Some(1000), 80, 50, true),
            AutoTypoCorrectionStrength::Standard => (650, 900, Some(950), 75, 50, true),
            AutoTypoCorrectionStrength::Aggressive => (550, 800, None, 55, 40, false),
        };
    if let Some(lm_delta_tenths) = confidence.lm_delta_tenths {
        if lm_delta_tenths < lm_delta_min {
            return false;
        }
        if matches!(strength, AutoTypoCorrectionStrength::Conservative)
            && confidence.orig_min_tok_lp_tenths.is_some_and(|lp| lp > -65)
            && lm_delta_tenths < 120
        {
            return false;
        }
    }
    if let Some(lm_mean_delta_hundredths) = confidence.lm_mean_delta_hundredths {
        if lm_mean_delta_hundredths < lm_mean_delta_min {
            return false;
        }
    }
    let gain_tenths = confidence.gain_tenths;
    let passes_base = if touches_tail {
        gain_tenths >= tail_min
    } else if has_floating_ascii {
        gain_tenths >= 550
    } else {
        gain_tenths >= non_tail_min
    };
    let passes_disambiguation = !confidence.has_alt_reading
        || (has_floating_ascii && !touches_tail)
        || (alt_min.is_none_or(|min| gain_tenths >= min)
            && (!require_clear_lead || confidence.clear_lead));
    passes_base && passes_disambiguation
}

fn can_auto_apply_inner(
    input: &str,
    surface: &str,
    channel_confidence: Option<super::ChannelConfidence>,
    strength: AutoTypoCorrectionStrength,
) -> bool {
    if !strength.is_enabled() {
        return false;
    }
    if super::learning::is_auto_apply_suppressed(input, surface) {
        return false;
    }
    can_auto_apply(input, surface)
        || channel_confidence.is_some_and(|c| {
            can_auto_apply_channel_repair_with_strength(input, surface, c, strength)
        })
}

pub fn can_auto_apply_suggestion(input: &str, suggestion: &TypoSuggestion) -> bool {
    can_auto_apply_inner(
        input,
        &suggestion.surface,
        suggestion.channel_confidence,
        AutoTypoCorrectionStrength::Standard,
    )
}

/// Automatic correction requires independent, narrow evidence. Model probability
/// or repeated identical generations alone cannot certify the user's intention.
pub fn can_auto_apply(input: &str, surface: &str) -> bool {
    if super::reading_check::user_dictionary_contains_reading(input) {
        return false;
    }
    if let Some(m) = lookup_learned_typo(input) {
        if m.reading == input && m.surface == surface && m.count >= 3 {
            return true;
        }
    }
    if known_reading(input) {
        return false;
    }
    // Require a unique adjacent-key reconstruction, not the first dictionary hit.
    let Some(reading) = romaji_decoder::unique_adjacent_correction(input) else {
        return false;
    };
    surface == reading || typo_variant::lookup_surface(&reading).is_some_and(|s| s == surface)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn native_unresolved_terminal_n_waits_without_calling_a_model() {
        struct NoInference;
        impl runtime::CompletionBackend for NoInference {
            fn read_learning(&self) -> bool {
                false
            }
            fn complete(&self, _: u16, _: &str, _: &Value, _: u64) -> Option<Value> {
                panic!("an unresolved terminal n must wait for the next key");
            }
        }
        let config = AiAssistConfig {
            enabled: true,
            corrector_port: 0,
            ..Default::default()
        };
        runtime::with_backend(Box::new(NoInference), || {
            for input in ["あしたn", "よろすくn", "しりょうn"] {
                assert!(suggest_composition("", input, input, &config).is_none());
            }
        });
    }
    #[test]
    fn exact_repairs_are_available_without_inference_but_partial_keys_are_not() {
        let config = AiAssistConfig {
            enabled: true,
            corrector_port: 1,
            ..Default::default()
        };
        for (input, expected) in [
            ("きんにちは", "こんにちは"),
            ("くらおど", "くらうど"),
            ("おひょ", "おはよう"),
            ("てそと", "てすと"),
        ] {
            let proposal = suggest_composition("", input, input, &config).unwrap();
            assert_eq!(proposal.surface, expected);
            assert!(!proposal.learned);
            assert!(!can_auto_apply(input, expected));
        }
        assert!(suggest("", "きっp", &config).is_none());
        assert!(suggest("", "おkせr", &config).is_none());
        assert!(suggest("", "おかえり", &config).is_none());
    }
    #[test]
    fn model_proposals_need_a_local_reading_change_without_shortening_the_sentence() {
        assert!(supported_reading_change("おkせり", "おかえり"));
        assert!(supported_reading_change(
            "ありがとうございまし",
            "ありがとうございます"
        ));
        assert!(!supported_reading_change(
            "おめでとう！よかったね",
            "おめでとう"
        ));
        assert!(!supported_reading_change(
            "おしらせします",
            "おしらせします"
        ));
        assert!(!supported_reading_change("sushi", "すし"));
        assert!(!supported_reading_change("ai", "あい"));
        assert!(reading_change_distance(&"あ".repeat(129), "あ").is_none());
    }
    #[test]
    fn unified_correction_converts_repaired_readings_via_main_model_and_never_sends_raw_input() {
        use std::sync::{
            atomic::{AtomicUsize, Ordering},
            Arc, Mutex,
        };

        struct MockUnifiedBackend {
            repair: Option<Value>,
            reply: Value,
            calls: Arc<Mutex<Vec<(u16, String)>>>,
        }
        impl runtime::CompletionBackend for MockUnifiedBackend {
            fn read_learning(&self) -> bool {
                false
            }
            fn allow_native_worker(&self) -> bool {
                true
            }
            fn wait_for_native_worker(&self) -> bool {
                true
            }
            fn complete(
                &self,
                port: u16,
                _path: &str,
                body: &Value,
                _timeout_ms: u64,
            ) -> Option<Value> {
                self.calls
                    .lock()
                    .unwrap()
                    .push((port, body["prompt"].as_str().unwrap_or_default().to_owned()));
                Some(self.reply.clone())
            }
            fn keyboard_repair(
                &self,
                _raw: &str,
                _input: &str,
                _context: &str,
                _timeout_ms: u64,
            ) -> Option<Option<Value>> {
                Some(self.repair.clone())
            }
        }

        let config = AiAssistConfig {
            enabled: true,
            corrector_port: runtime::PREDICTION_SERVER_PORT,
            ..Default::default()
        };

        // 1. Repaired reading from keyboard channel is returned directly without /completion.
        clear_cache();
        let sent_calls = Arc::new(Mutex::new(Vec::new()));
        let backend = MockUnifiedBackend {
            repair: Some(json!({
                "observed": "おせわになております",
                "reading": "おせわになっております",
                "gain": 45.0
            })),
            reply: json!({"content": "お世話になっております", "stopped_eos": true}),
            calls: sent_calls.clone(),
        };
        runtime::with_backend(Box::new(backend), || {
            let suggestion =
                suggest("確認をお願いします。", "おせわになております", &config).unwrap();
            assert_eq!(suggestion.surface, "おせわになっております");
            assert_eq!(suggestion.token_reading, "おせわになております");
        });
        {
            let recorded = sent_calls.lock().unwrap();
            assert!(recorded.is_empty());
        }

        // 2. Same reading as input returns None without calling /completion.
        clear_cache();
        let unchanged_calls = Arc::new(Mutex::new(Vec::new()));
        let unchanged_backend = MockUnifiedBackend {
            repair: Some(json!({
                "observed": "おせわになております",
                "reading": "おせわになております",
                "gain": 45.0
            })),
            reply: json!({"content": "お世話になっております", "stopped_eos": true}),
            calls: unchanged_calls.clone(),
        };
        runtime::with_backend(Box::new(unchanged_backend), || {
            assert!(suggest("確認をお願いします。", "おせわになております", &config).is_none());
        });
        assert!(unchanged_calls.lock().unwrap().is_empty());

        // 3. Unrepaired input is never sent to /completion when no repair candidate exists.
        clear_cache();
        struct NoRawInferBackend {
            calls: Arc<Mutex<Vec<String>>>,
            repair_calls: Arc<AtomicUsize>,
        }
        impl runtime::CompletionBackend for NoRawInferBackend {
            fn read_learning(&self) -> bool {
                false
            }
            fn allow_native_worker(&self) -> bool {
                true
            }
            fn wait_for_native_worker(&self) -> bool {
                true
            }
            fn complete(
                &self,
                _port: u16,
                _path: &str,
                body: &Value,
                _timeout_ms: u64,
            ) -> Option<Value> {
                self.calls
                    .lock()
                    .unwrap()
                    .push(body["prompt"].as_str().unwrap_or_default().to_owned());
                Some(json!({"content": "宜しく", "stopped_eos": true}))
            }
            fn keyboard_repair(
                &self,
                _raw: &str,
                input: &str,
                _context: &str,
                _timeout_ms: u64,
            ) -> Option<Option<Value>> {
                self.repair_calls.fetch_add(1, Ordering::SeqCst);
                Some(Some(json!({"observed": input})))
            }
        }
        let calls = Arc::new(Mutex::new(Vec::new()));
        let repair_calls = Arc::new(AtomicUsize::new(0));
        let guard_backend = NoRawInferBackend {
            calls: calls.clone(),
            repair_calls: repair_calls.clone(),
        };
        runtime::with_backend(Box::new(guard_backend), || {
            assert!(suggest("", "よろすく", &config).is_none());
            assert!(calls.lock().unwrap().is_empty());
            assert_eq!(repair_calls.load(Ordering::SeqCst), 1);

            // Heuristic-only entrypoint skips channel repair while preserving deterministic heuristics.
            let heuristic = suggest_composition_heuristic("", "ありあとう", "ありあとう", &config);
            assert_eq!(heuristic.unwrap().surface, "ありがとう");
            assert_eq!(repair_calls.load(Ordering::SeqCst), 1);
            assert!(calls.lock().unwrap().is_empty());
        });
    }
    #[test]
    fn corrector_keeps_whole_input_and_has_room_to_finish() {
        let input = "おせわになております";
        let p = payload("昨日のご相談について。", input).unwrap();
        assert!(p["prompt"]
            .as_str()
            .unwrap()
            .ends_with(&format!("\u{EE00}{}\u{EE01}", to_katakana(input))));
        assert!(p["n_predict"].as_u64().unwrap() >= 32);
        assert_eq!(p["cache_prompt"], json!(true));
        assert_eq!(p["id_slot"], json!(0));
        assert!(payload("", &"あ".repeat(129)).is_none());
    }
    #[test]
    fn long_input_uses_punctuation_and_preserves_converted_prefix() {
        let input = format!("{}。おkせり", "あ".repeat(128));
        let baseline = format!("{}。おkせり", "亜".repeat(128));
        let (prefix, target) = trailing_phrase(&input, &baseline).unwrap();
        assert_eq!(target, "おkせり");
        assert_eq!(prefix, format!("{}。", "亜".repeat(128)));
        assert!(trailing_phrase(&"あ".repeat(150), "亜").is_none());
        assert!(trailing_phrase(&input, "句読点なし").is_none());
    }
    #[test]
    fn corrector_rejects_exhausted_and_malformed_output() {
        for field in [
            json!({"stopped_limit":true}),
            json!({"truncated":true}),
            json!({"stop_type":"limit"}),
            json!({"tokens_predicted":32}),
        ] {
            let mut r = field;
            r["content"] = json!("お世話になってお");
            assert!(completed_surface(&r, "おせわになております", 32).is_none());
        }
        assert_eq!(
            completed_surface(
                &json!({"content":"お世話になっております","stopped_eos":true}),
                "おせわになております",
                32
            )
            .as_deref(),
            Some("お世話になっております")
        );
        assert!(completed_surface(&json!({"content":"a\n別の文"}), "てすと", 32).is_none());
    }
    #[test]
    fn corrector_does_not_rewrite_known_clean_input() {
        let config = AiAssistConfig {
            enabled: true,
            corrector_port: 1,
            ..Default::default()
        };
        assert!(suggest("", "おかえり", &config).is_none());
        assert!(!can_auto_apply("おかえり", "お帰る"));
        assert!(!can_auto_apply("あした", "明後日"));
        assert!(can_auto_apply("おkせり", "おかえり"));
        assert!(!can_auto_apply("おkせr", "おかえり"));
        assert!(!can_auto_apply("okseri", "おかえり"));
    }
    #[test]
    fn nam_masks_and_restores_digits_without_corrupting_english_words() {
        let (masked_candy, digits_candy) = mask_digits_with_nam("１００えんのあめ");
        assert_eq!(masked_candy, "namえんのあめ");
        assert_eq!(digits_candy, vec!["100"]);
        assert_eq!(restore_nam_digits("nam円の飴", &digits_candy), "100円の飴");

        let (masked_date, digits_date) = mask_digits_with_nam("１がつ１にち");
        assert_eq!(masked_date, "namがつnamにち");
        assert_eq!(digits_date, vec!["1", "1"]);
        assert_eq!(restore_nam_digits("nam月nam日", &digits_date), "1月1日");

        let (masked_tech, digits_tech) = mask_digits_with_nam("Wi-Fi 6EとBluetooth 5.4");
        assert_eq!(masked_tech, "Wi-Fi namEとBluetooth nam.nam");
        assert_eq!(digits_tech, vec!["6", "5", "4"]);
        assert_eq!(
            restore_nam_digits("Wi-Fi namEとBluetooth nam.nam", &digits_tech),
            "Wi-Fi 6EとBluetooth 5.4"
        );

        let (masked_sql, digits_sql) = mask_digits_with_nam("SELECT name FROM customers");
        assert_eq!(masked_sql, "SELECT name FROM customers");
        assert!(digits_sql.is_empty());
        assert_eq!(
            restore_nam_digits("SELECT name FROM customers", &[String::from("10")]),
            "SELECT name FROM customers"
        );
        assert_eq!(
            restore_nam_digits("SELECT nameです dynamic", &[String::from("10")]),
            "SELECT nameです dynamic"
        );
        assert_eq!(
            restore_nam_digits("nambonまとめて持つ", &[String::from("3")]),
            "3bonまとめて持つ"
        );
    }

    #[test]
    fn input_hints_are_forwarded_only_for_unsplit_compositions() {
        use std::sync::{Arc, Mutex};
        #[derive(Clone)]
        struct CaptureBackend(Arc<Mutex<Vec<(String, String, String, String)>>>);
        impl runtime::CompletionBackend for CaptureBackend {
            fn allow_native_worker(&self) -> bool {
                true
            }
            fn wait_for_native_worker(&self) -> bool {
                true
            }
            fn complete(&self, _: u16, _: &str, _: &Value, _: u64) -> Option<Value> {
                None
            }
            fn keyboard_repair_with_hints(
                &self,
                raw: &str,
                input: &str,
                _context: &str,
                touch_hints: &str,
                input_mode: &str,
                _timeout_ms: u64,
            ) -> Option<Option<Value>> {
                self.0.lock().unwrap().push((
                    raw.to_owned(),
                    input.to_owned(),
                    touch_hints.to_owned(),
                    input_mode.to_owned(),
                ));
                Some(None)
            }
        }
        let calls = Arc::new(Mutex::new(Vec::new()));
        let config = AiAssistConfig {
            enabled: true,
            corrector_port: 12000,
            ..AiAssistConfig::default()
        };
        runtime::with_backend(Box::new(CaptureBackend(calls.clone())), || {
            let _ = suggest_composition_with_input_hints(
                "",
                "pもってる",
                "P持ってる",
                "pmotteru",
                "0:o=0.85",
                "qwerty",
                &config,
            );
            let long_prefix_input = format!("{}。おねがいすます", "あ".repeat(126));
            let long_prefix_base = format!("{}。お願いすます", "あ".repeat(126));
            let _ = suggest_composition_with_input_hints(
                "",
                &long_prefix_input,
                &long_prefix_base,
                "",
                "1:し=0.80",
                "flick",
                &config,
            );
        });
        let recorded = calls.lock().unwrap();
        assert_eq!(recorded.len(), 2);
        assert_eq!(
            recorded[0],
            (
                "pmotteru".to_owned(),
                "pもってる".to_owned(),
                "0:o=0.85".to_owned(),
                "qwerty".to_owned()
            )
        );
        assert_eq!(
            recorded[1],
            (
                String::new(),
                "おねがいすます".to_owned(),
                String::new(),
                "flick".to_owned()
            )
        );
    }

    #[test]
    fn plan_b_channel_auto_apply_balances_tail_ambiguity_and_floating_ascii() {
        let _dict_guard = super::super::USER_DICTIONARY_TEST_LOCK.lock().unwrap();
        let conf = |gain_tenths, has_alt_reading| super::super::ChannelConfidence {
            gain_tenths,
            has_alt_reading,
            clear_lead: false,
            lm_delta_tenths: None,
            lm_mean_delta_hundredths: None,
            orig_min_tok_lp_tenths: None,
        };
        let conf_lead = |gain_tenths, has_alt_reading| super::super::ChannelConfidence {
            clear_lead: has_alt_reading,
            ..conf(gain_tenths, has_alt_reading)
        };
        // Non-tail kana: >= 65.0 without alt_reading; >= 95.0 with alt_reading and clear_lead.
        assert!(!can_auto_apply_channel_repair(
            "おせわになております",
            "おせわになっております",
            conf(649, false)
        ));
        assert!(can_auto_apply_channel_repair(
            "おせわになております",
            "おせわになっております",
            conf(650, false)
        ));
        assert!(!can_auto_apply_channel_repair(
            "おせわになております",
            "おせわになっております",
            conf(950, true)
        ));
        assert!(!can_auto_apply_channel_repair(
            "おせわになております",
            "おせわになっております",
            conf_lead(949, true)
        ));
        assert!(can_auto_apply_channel_repair(
            "おせわになております",
            "おせわになっております",
            conf_lead(950, true)
        ));

        // Tail-substituting kana: >= 90.0 without alt_reading; >= 95.0 with alt_reading and clear_lead.
        assert!(!can_auto_apply_channel_repair(
            "おねがいしまし",
            "おねがいします",
            conf(899, false)
        ));
        assert!(can_auto_apply_channel_repair(
            "おねがいしまし",
            "おねがいします",
            conf(900, false)
        ));
        assert!(!can_auto_apply_channel_repair(
            "おねがいしまし",
            "おねがいします",
            conf(950, true)
        ));
        assert!(!can_auto_apply_channel_repair(
            "おねがいしまし",
            "おねがいします",
            conf_lead(949, true)
        ));
        assert!(can_auto_apply_channel_repair(
            "おねがいしまし",
            "おねがいします",
            conf_lead(950, true)
        ));

        // Tail-appending completions must never auto-apply (even with high gain or floating ASCII),
        // because the user may still be typing the trailing characters.
        for (orig, cand) in [
            ("ふるいしゃしんをいちま", "ふるいしゃしんをいちまい"),
            ("あんAをさいよ", "あなをさいよう"),
            ("ありがとうごさいま", "ありがとうございます"),
            ("ごかくにんくださ", "ごかくにんください"),
        ] {
            for strength in [
                AutoTypoCorrectionStrength::Conservative,
                AutoTypoCorrectionStrength::Standard,
                AutoTypoCorrectionStrength::Aggressive,
            ] {
                assert!(
                    !can_auto_apply_channel_repair_with_strength(
                        orig,
                        cand,
                        conf(1500, false),
                        strength,
                    ),
                    "tail append must not auto-apply: {orig} -> {cand} ({strength:?})"
                );
            }
        }

        // Floating ASCII must not bypass the tail threshold when the final kana is substituted.
        assert!(!can_auto_apply_channel_repair(
            "おkせろ",
            "おかえり",
            conf(550, false)
        ));
        assert!(!can_auto_apply_channel_repair(
            "おkせろ",
            "おかえり",
            conf(899, false)
        ));
        assert!(can_auto_apply_channel_repair(
            "おkせろ",
            "おかえり",
            conf(900, false)
        ));

        // Floating ASCII: automatic application requires an uncontested repair.
        assert!(!can_auto_apply_channel_repair(
            "pもってる",
            "おもってる",
            conf(549, false)
        ));
        assert!(can_auto_apply_channel_repair(
            "pもってる",
            "おもってる",
            conf(550, false)
        ));
        assert!(can_auto_apply_channel_repair(
            "かlど",
            "かーど",
            conf(550, false)
        ));
        assert!(!can_auto_apply_channel_repair(
            "しmばし",
            "しまし",
            conf(1500, true)
        ));
        let competing = TypoSuggestion {
            surface: "しまし".into(),
            token_reading: "しmばし".into(),
            token_surface: "しまし".into(),
            learned: false,
            channel_confidence: Some(conf(1500, true)),
        };
        assert!(!can_auto_apply_composition_suggestion_with_strength(
            "しmばし",
            "しmばし",
            &competing,
            AutoTypoCorrectionStrength::Standard,
        ));
        assert!(can_auto_apply_channel_repair(
            "しmばしえきでまちあわせ",
            "しんばしえきでまちあわせ",
            super::super::ChannelConfidence {
                clear_lead: true,
                ..conf(1500, true)
            }
        ));

        // Pending romaji tail and user dictionary readings remain blocked.
        assert!(!can_auto_apply_channel_repair(
            "さっかl",
            "さっかー",
            conf(1500, false)
        ));
        super::super::set_user_dictionary_vocabulary([("おせわになております", "登録語")]);
        let blocked_by_user_dict = can_auto_apply_channel_repair(
            "おせわになております",
            "おせわになっております",
            conf(1500, false),
        );
        super::super::set_user_dictionary_vocabulary(std::iter::empty());
        assert!(!blocked_by_user_dict);
    }

    #[test]
    fn auto_apply_strength_presets_match_plan_a_b_c_and_off() {
        let _dict_guard = super::super::USER_DICTIONARY_TEST_LOCK.lock().unwrap();
        let conf = |gain_tenths, has_alt_reading| super::super::ChannelConfidence {
            gain_tenths,
            has_alt_reading,
            clear_lead: false,
            lm_delta_tenths: None,
            lm_mean_delta_hundredths: None,
            orig_min_tok_lp_tenths: None,
        };
        let conf_lead = |gain_tenths, has_alt_reading| super::super::ChannelConfidence {
            clear_lead: has_alt_reading,
            ..conf(gain_tenths, has_alt_reading)
        };
        let non_tail = ("おせわになております", "おせわになっております");
        let tail = ("おねがいしまし", "おねがいします");

        // Off blocks both channel repairs and dictionary/floating-consonant auto-apply.
        assert!(!can_auto_apply_channel_repair_with_strength(
            non_tail.0,
            non_tail.1,
            conf(1500, false),
            AutoTypoCorrectionStrength::Off,
        ));
        let off_floating = TypoSuggestion {
            surface: "おかえり".into(),
            token_reading: "おkせり".into(),
            token_surface: "おかえり".into(),
            learned: false,
            channel_confidence: Some(conf(1500, false)),
        };
        assert!(!can_auto_apply_composition_suggestion_with_strength(
            "おkせり",
            "おkせり",
            &off_floating,
            AutoTypoCorrectionStrength::Off,
        ));

        // Non-tail boundaries: Aggressive 550, Standard 650, Conservative 700.
        assert!(!can_auto_apply_channel_repair_with_strength(
            non_tail.0,
            non_tail.1,
            conf(549, false),
            AutoTypoCorrectionStrength::Aggressive,
        ));
        assert!(can_auto_apply_channel_repair_with_strength(
            non_tail.0,
            non_tail.1,
            conf(550, false),
            AutoTypoCorrectionStrength::Aggressive,
        ));
        assert!(can_auto_apply_channel_repair_with_strength(
            non_tail.0,
            non_tail.1,
            conf(600, false),
            AutoTypoCorrectionStrength::Aggressive,
        ));
        assert!(!can_auto_apply_channel_repair_with_strength(
            non_tail.0,
            non_tail.1,
            conf(600, false),
            AutoTypoCorrectionStrength::Standard,
        ));
        assert!(can_auto_apply_channel_repair_with_strength(
            non_tail.0,
            non_tail.1,
            conf(650, false),
            AutoTypoCorrectionStrength::Standard,
        ));
        assert!(!can_auto_apply_channel_repair_with_strength(
            non_tail.0,
            non_tail.1,
            conf(650, false),
            AutoTypoCorrectionStrength::Conservative,
        ));
        assert!(can_auto_apply_channel_repair_with_strength(
            non_tail.0,
            non_tail.1,
            conf(700, false),
            AutoTypoCorrectionStrength::Conservative,
        ));

        // Tail boundaries: Aggressive 800, Standard 900, Conservative 950.
        assert!(can_auto_apply_channel_repair_with_strength(
            tail.0,
            tail.1,
            conf(800, false),
            AutoTypoCorrectionStrength::Aggressive,
        ));
        assert!(!can_auto_apply_channel_repair_with_strength(
            tail.0,
            tail.1,
            conf(850, false),
            AutoTypoCorrectionStrength::Standard,
        ));
        assert!(can_auto_apply_channel_repair_with_strength(
            tail.0,
            tail.1,
            conf(900, false),
            AutoTypoCorrectionStrength::Standard,
        ));
        assert!(!can_auto_apply_channel_repair_with_strength(
            tail.0,
            tail.1,
            conf(900, false),
            AutoTypoCorrectionStrength::Conservative,
        ));
        assert!(can_auto_apply_channel_repair_with_strength(
            tail.0,
            tail.1,
            conf(950, false),
            AutoTypoCorrectionStrength::Conservative,
        ));

        // Contested (has_alt_reading = true): Aggressive ignores gate, Standard >= 950 with clear_lead,
        // Conservative >= 1000 with clear_lead.
        assert!(can_auto_apply_channel_repair_with_strength(
            non_tail.0,
            non_tail.1,
            conf(750, true),
            AutoTypoCorrectionStrength::Aggressive,
        ));
        assert!(!can_auto_apply_channel_repair_with_strength(
            non_tail.0,
            non_tail.1,
            conf(750, true),
            AutoTypoCorrectionStrength::Standard,
        ));
        assert!(!can_auto_apply_channel_repair_with_strength(
            non_tail.0,
            non_tail.1,
            conf(950, true),
            AutoTypoCorrectionStrength::Standard,
        ));
        assert!(can_auto_apply_channel_repair_with_strength(
            non_tail.0,
            non_tail.1,
            conf_lead(950, true),
            AutoTypoCorrectionStrength::Standard,
        ));
        assert!(!can_auto_apply_channel_repair_with_strength(
            non_tail.0,
            non_tail.1,
            conf_lead(950, true),
            AutoTypoCorrectionStrength::Conservative,
        ));
        assert!(!can_auto_apply_channel_repair_with_strength(
            non_tail.0,
            non_tail.1,
            conf(1000, true),
            AutoTypoCorrectionStrength::Conservative,
        ));
        assert!(can_auto_apply_channel_repair_with_strength(
            non_tail.0,
            non_tail.1,
            conf_lead(1000, true),
            AutoTypoCorrectionStrength::Conservative,
        ));
    }

    #[test]
    fn channel_auto_apply_enforces_pre_vs_post_lm_likelihood_deltas() {
        let _dict_guard = super::super::USER_DICTIONARY_TEST_LOCK.lock().unwrap();
        let make =
            |gain_tenths, lm_delta_tenths, lm_mean_delta_hundredths, orig_min_tok_lp_tenths| {
                super::super::ChannelConfidence {
                    gain_tenths,
                    has_alt_reading: false,
                    clear_lead: false,
                    lm_delta_tenths: Some(lm_delta_tenths),
                    lm_mean_delta_hundredths: Some(lm_mean_delta_hundredths),
                    orig_min_tok_lp_tenths: Some(orig_min_tok_lp_tenths),
                }
            };
        let non_tail = ("おせわになております", "おせわになっております");

        // Dictionary-driven gain where LM actually got worse (e.g. ESP32 -> えそ32) must never auto-apply.
        for strength in [
            AutoTypoCorrectionStrength::Conservative,
            AutoTypoCorrectionStrength::Standard,
            AutoTypoCorrectionStrength::Aggressive,
        ] {
            assert!(!can_auto_apply_channel_repair_with_strength(
                non_tail.0,
                non_tail.1,
                make(1628, -150, -84, -105),
                strength,
            ));
        }

        // Weak per-token LM improvement (lm_mean_delta = 0.39) is blocked across all strengths.
        for strength in [
            AutoTypoCorrectionStrength::Conservative,
            AutoTypoCorrectionStrength::Standard,
            AutoTypoCorrectionStrength::Aggressive,
        ] {
            assert!(!can_auto_apply_channel_repair_with_strength(
                non_tail.0,
                non_tail.1,
                make(800, 69, 39, -79),
                strength,
            ));
        }

        // Aggressive allows lm_delta >= 5.5 and lm_mean_delta >= 0.40; Standard/Conservative reject it.
        assert!(can_auto_apply_channel_repair_with_strength(
            non_tail.0,
            non_tail.1,
            make(650, 55, 40, -90),
            AutoTypoCorrectionStrength::Aggressive,
        ));
        assert!(!can_auto_apply_channel_repair_with_strength(
            non_tail.0,
            non_tail.1,
            make(650, 55, 40, -90),
            AutoTypoCorrectionStrength::Standard,
        ));

        // Standard requires lm_delta >= 7.5 and lm_mean_delta >= 0.50; Conservative requires lm_delta >= 8.0.
        assert!(!can_auto_apply_channel_repair_with_strength(
            non_tail.0,
            non_tail.1,
            make(750, 74, 50, -90),
            AutoTypoCorrectionStrength::Standard,
        ));
        assert!(can_auto_apply_channel_repair_with_strength(
            non_tail.0,
            non_tail.1,
            make(750, 75, 50, -90),
            AutoTypoCorrectionStrength::Standard,
        ));
        assert!(!can_auto_apply_channel_repair_with_strength(
            non_tail.0,
            non_tail.1,
            make(750, 75, 50, -90),
            AutoTypoCorrectionStrength::Conservative,
        ));
        assert!(can_auto_apply_channel_repair_with_strength(
            non_tail.0,
            non_tail.1,
            make(750, 80, 50, -90),
            AutoTypoCorrectionStrength::Conservative,
        ));

        // Conservative requires stronger lm_delta (>= 12.0) when the original reading has no broken token (orig_min_tok_lp > -6.5).
        assert!(!can_auto_apply_channel_repair_with_strength(
            non_tail.0,
            non_tail.1,
            make(950, 117, 107, -63),
            AutoTypoCorrectionStrength::Conservative,
        ));
        assert!(can_auto_apply_channel_repair_with_strength(
            non_tail.0,
            non_tail.1,
            make(950, 120, 107, -63),
            AutoTypoCorrectionStrength::Conservative,
        ));
    }

    #[test]
    fn english_fallback_promotes_low_likelihood_english_words_without_japanese_false_positives() {
        let _dict_guard = super::super::USER_DICTIONARY_TEST_LOCK.lock().unwrap();
        let ll = |lm_mean_h, path_t| super::super::keyboard_hybrid::JapaneseLikelihood {
            orig_lm_mean_hundredths: lm_mean_h,
            orig_min_tok_lp_tenths: Some(-110),
            orig_path_score_tenths: path_t,
        };

        // Built-in supplement vocabulary recognizes modern tech terms even without external cache.
        assert!(is_english_dictionary_word("android"));
        assert!(is_english_dictionary_word("GitHub"));
        assert!(is_english_dictionary_word("python"));
        assert!(is_english_dictionary_word("cloudflare"));
        assert!(is_english_dictionary_word("anthropic"));
        assert!(is_english_dictionary_word("postgresql"));
        assert!(is_english_dictionary_word("PayPay"));
        assert!(is_english_dictionary_word("Qiita"));
        assert!(!is_english_dictionary_word("kyouha"));
        assert!(!is_english_dictionary_word("an"));

        // Floating-ASCII English words (e.g. android -> あんdろいd, github -> ぎてゅb) promote.
        assert!(should_promote_english_candidate(
            "android",
            "あんdろいd",
            ll(-471, -898)
        ));
        assert!(should_promote_english_candidate(
            "github",
            "ぎてゅb",
            ll(-682, -744)
        ));
        assert!(should_promote_english_candidate(
            "rust",
            "るst",
            ll(-600, -837)
        ));

        // 3-letter single-trailing-consonant prefixes (mid-typing Japanese) stay blocked.
        assert!(!should_promote_english_candidate(
            "and",
            "あんd",
            ll(-552, -424)
        ));
        assert!(!should_promote_english_candidate(
            "set",
            "せt",
            ll(-679, -431)
        ));
        assert!(!should_promote_english_candidate(
            "mat",
            "まt",
            ll(-633, -448)
        ));

        // Pure-kana readings: unnatural Japanese (`file` -> `ふぃぇ`, `gemini` -> `げみに`) promotes,
        // while natural Japanese words (`sushi` -> `すし`, `core` -> `これ`, `make` -> `まけ`) do not.
        assert!(should_promote_english_candidate(
            "file",
            "ふぃぇ",
            ll(-565, -254)
        ));
        assert!(should_promote_english_candidate(
            "gemini",
            "げみに",
            ll(-547, -141)
        ));
        assert!(!should_promote_english_candidate(
            "sushi",
            "すし",
            ll(-533, -39)
        ));
        assert!(!should_promote_english_candidate(
            "core",
            "これ",
            ll(-444, -38)
        ));
        assert!(!should_promote_english_candidate(
            "make",
            "まけ",
            ll(-498, -77)
        ));
        assert!(!should_promote_english_candidate(
            "tone",
            "とね",
            ll(-528, -40)
        ));
    }

    #[test]
    fn auto_refinement_refines_reverts_confirms_and_detects_trailing_typos() {
        use std::sync::{Arc, Mutex};
        let _dict_guard = super::super::USER_DICTIONARY_TEST_LOCK.lock().unwrap();
        struct SeqBackend {
            calls: Arc<Mutex<Vec<(String, String)>>>,
            replies: Arc<Mutex<Vec<Option<Value>>>>,
        }
        impl runtime::CompletionBackend for SeqBackend {
            fn allow_native_worker(&self) -> bool {
                true
            }
            fn wait_for_native_worker(&self) -> bool {
                true
            }
            fn complete(&self, _: u16, _: &str, _: &Value, _: u64) -> Option<Value> {
                None
            }
            fn keyboard_repair_with_hints(
                &self,
                raw: &str,
                input: &str,
                _context: &str,
                _touch_hints: &str,
                _input_mode: &str,
                _timeout_ms: u64,
            ) -> Option<Option<Value>> {
                self.calls
                    .lock()
                    .unwrap()
                    .push((input.to_owned(), raw.to_owned()));
                self.replies.lock().unwrap().remove(0).map(Some)
            }
        }
        let config = AiAssistConfig {
            enabled: true,
            corrector_port: 12000,
            ..AiAssistConfig::default()
        };

        // 1. Refinement auto-apply & hysteresis.
        let calls = Arc::new(Mutex::new(Vec::new()));
        let replies = Arc::new(Mutex::new(vec![
            Some(
                json!({"observed": "しゅてんします", "reading": "しゅってんします", "gain": 82.0}),
            ),
            Some(
                json!({"observed": "しゅてんします", "reading": "しゅってんします", "alt_reading": "しゅうてんします", "gain": 82.0}),
            ),
        ]));
        runtime::with_backend(
            Box::new(SeqBackend {
                calls: calls.clone(),
                replies,
            }),
            || {
                let ctx = AutoRefinementContext {
                    origin_reading: "しゅてんします",
                    origin_raw: "shutenshimasu",
                    origin_touch_hints: "",
                    applied_prefix: "しゅうてん",
                };
                match suggest_auto_refinement(
                    "",
                    "しゅうてんします",
                    "終点します",
                    "",
                    "",
                    "qwerty",
                    &ctx,
                    AutoTypoCorrectionStrength::Standard,
                    &config,
                ) {
                    CorrectionOutcome::Suggestion {
                        suggestion,
                        auto_apply,
                        channel_backed,
                    } => {
                        assert_eq!(suggestion.surface, "しゅってんします");
                        assert!(auto_apply);
                        assert!(channel_backed);
                    }
                    other => panic!("expected refinement auto-apply, got {other:?}"),
                }
                match suggest_auto_refinement(
                    "",
                    "しゅうてんします",
                    "終点します",
                    "",
                    "",
                    "qwerty",
                    &ctx,
                    AutoTypoCorrectionStrength::Standard,
                    &config,
                ) {
                    CorrectionOutcome::Suggestion {
                        suggestion,
                        auto_apply,
                        ..
                    } => {
                        assert_eq!(suggestion.surface, "しゅってんします");
                        assert!(!auto_apply);
                    }
                    other => panic!("expected manual refinement proposal, got {other:?}"),
                }
            },
        );
        assert_eq!(calls.lock().unwrap()[0].1, "shutenshimasu");

        // 2. 0ms dict/user-dict auto-revert with zero worker calls.
        super::super::set_user_dictionary_vocabulary([("しゅてんどうじ", "酒呑童子")]);
        let dict_calls = Arc::new(Mutex::new(Vec::new()));
        runtime::with_backend(
            Box::new(SeqBackend {
                calls: dict_calls.clone(),
                replies: Arc::new(Mutex::new(Vec::new())),
            }),
            || {
                let ctx = AutoRefinementContext {
                    origin_reading: "しゅてんどうじ",
                    origin_raw: "shutendouji",
                    origin_touch_hints: "",
                    applied_prefix: "しゅうてん",
                };
                assert_eq!(
                    suggest_auto_refinement(
                        "",
                        "しゅうてんどうじ",
                        "終点童子",
                        "",
                        "",
                        "qwerty",
                        &ctx,
                        AutoTypoCorrectionStrength::Standard,
                        &config,
                    ),
                    CorrectionOutcome::RevertToOrigin
                );
            },
        );
        super::super::set_user_dictionary_vocabulary(std::iter::empty());
        assert!(dict_calls.lock().unwrap().is_empty());

        // 3. Model-clean auto-revert vs safety gates (timeout, trailing<2, origin>24, floating ASCII, Off).
        let revert_calls = Arc::new(Mutex::new(Vec::new()));
        let revert_replies = Arc::new(Mutex::new(vec![
            Some(json!({"observed": "しゅてんどうじ"})),
            None,
            Some(json!({"observed": "しゅてんだ"})),
            Some(json!({"observed": "きょおあいうえおかきくけこさしすせそたちつてとなにぬ"})),
            Some(json!({"observed": "しゅてんaあ"})),
            Some(json!({"observed": "しゅてんどうじ"})),
        ]));
        runtime::with_backend(
            Box::new(SeqBackend {
                calls: revert_calls.clone(),
                replies: revert_replies,
            }),
            || {
                assert_eq!(
                    suggest_auto_refinement(
                        "",
                        "しゅうてんどうじ",
                        "しゅうてんどうじ",
                        "",
                        "",
                        "qwerty",
                        &AutoRefinementContext {
                            origin_reading: "しゅてんどうじ",
                            origin_raw: "shutendouji",
                            origin_touch_hints: "",
                            applied_prefix: "しゅうてん",
                        },
                        AutoTypoCorrectionStrength::Standard,
                        &config,
                    ),
                    CorrectionOutcome::RevertToOrigin
                );
                // Timeout returns None, never RevertToOrigin.
                assert_eq!(
                    suggest_auto_refinement(
                        "",
                        "しゅうてんどうじ",
                        "しゅうてんどうじ",
                        "",
                        "",
                        "qwerty",
                        &AutoRefinementContext {
                            origin_reading: "しゅてんどうじ",
                            origin_raw: "shutendouji",
                            origin_touch_hints: "",
                            applied_prefix: "しゅうてん",
                        },
                        AutoTypoCorrectionStrength::Standard,
                        &config,
                    ),
                    CorrectionOutcome::None
                );
                // trailing.chars().count() < 2 must not revert on model clean.
                assert_eq!(
                    suggest_auto_refinement(
                        "",
                        "しゅうてんだ",
                        "しゅうてんだ",
                        "",
                        "",
                        "qwerty",
                        &AutoRefinementContext {
                            origin_reading: "しゅてんだ",
                            origin_raw: "shutenda",
                            origin_touch_hints: "",
                            applied_prefix: "しゅうてん",
                        },
                        AutoTypoCorrectionStrength::Standard,
                        &config,
                    ),
                    CorrectionOutcome::None
                );
                // origin.chars().count() > 24 must not revert on model clean.
                assert_eq!(
                    suggest_auto_refinement(
                        "",
                        "きょうあいうえおかきくけこさしすせそたちつてとなにぬ",
                        "今日あいうえおかきくけこさしすせそたちつてとなにぬ",
                        "",
                        "",
                        "qwerty",
                        &AutoRefinementContext {
                            origin_reading: "きょおあいうえおかきくけこさしすせそたちつてとなにぬ",
                            origin_raw: "",
                            origin_touch_hints: "",
                            applied_prefix: "きょう",
                        },
                        AutoTypoCorrectionStrength::Standard,
                        &config,
                    ),
                    CorrectionOutcome::None
                );
                // Pending romaji tail never sends worker or reverts.
                assert_eq!(
                    suggest_auto_refinement(
                        "",
                        "きょうはp",
                        "きょうはp",
                        "",
                        "",
                        "qwerty",
                        &AutoRefinementContext {
                            origin_reading: "きょおはp",
                            origin_raw: "",
                            origin_touch_hints: "",
                            applied_prefix: "きょうは",
                        },
                        AutoTypoCorrectionStrength::Standard,
                        &config,
                    ),
                    CorrectionOutcome::None
                );
                // Floating Latin inside origin also blocks model-clean auto-revert.
                assert_eq!(
                    suggest_auto_refinement(
                        "",
                        "しゅうてんaあ",
                        "しゅうてんaあ",
                        "",
                        "",
                        "qwerty",
                        &AutoRefinementContext {
                            origin_reading: "しゅてんaあ",
                            origin_raw: "",
                            origin_touch_hints: "",
                            applied_prefix: "しゅうてん",
                        },
                        AutoTypoCorrectionStrength::Standard,
                        &config,
                    ),
                    CorrectionOutcome::None
                );
                // Off strength never reverts.
                assert_eq!(
                    suggest_auto_refinement(
                        "",
                        "しゅうてんどうじ",
                        "しゅうてんどうじ",
                        "",
                        "",
                        "qwerty",
                        &AutoRefinementContext {
                            origin_reading: "しゅてんどうじ",
                            origin_raw: "shutendouji",
                            origin_touch_hints: "",
                            applied_prefix: "しゅうてん",
                        },
                        AutoTypoCorrectionStrength::Off,
                        &config,
                    ),
                    CorrectionOutcome::None
                );
            },
        );

        // 4. Confirmed correction takes exactly 1 worker call and returns None.
        let confirm_calls = Arc::new(Mutex::new(Vec::new()));
        let confirm_replies = Arc::new(Mutex::new(vec![Some(json!({
            "observed": "きょおはいいてんき",
            "reading": "きょうはいいてんき",
            "gain": 80.0
        }))]));
        runtime::with_backend(
            Box::new(SeqBackend {
                calls: confirm_calls.clone(),
                replies: confirm_replies,
            }),
            || {
                assert_eq!(
                    suggest_auto_refinement(
                        "",
                        "きょうはいいてんき",
                        "今日は良い天気",
                        "",
                        "",
                        "qwerty",
                        &AutoRefinementContext {
                            origin_reading: "きょおはいいてんき",
                            origin_raw: "kyoohaiitenki",
                            origin_touch_hints: "",
                            applied_prefix: "きょうは",
                        },
                        AutoTypoCorrectionStrength::Standard,
                        &config,
                    ),
                    CorrectionOutcome::None
                );
            },
        );
        assert_eq!(confirm_calls.lock().unwrap().len(), 1);

        // 5a. Trailing 2nd typo when candidate starts with origin_prefix preserves applied_prefix.
        let trail_replies_a = Arc::new(Mutex::new(vec![
            Some(json!({"observed": "きょおはあしだ", "reading": "きょおはあした", "gain": 85.0})),
            Some(json!({"observed": "きょうはあしだ", "reading": "きょうはあした", "gain": 92.0})),
        ]));
        runtime::with_backend(
            Box::new(SeqBackend {
                calls: Arc::new(Mutex::new(Vec::new())),
                replies: trail_replies_a,
            }),
            || match suggest_auto_refinement(
                "",
                "きょうはあしだ",
                "今日はあしだ",
                "",
                "",
                "qwerty",
                &AutoRefinementContext {
                    origin_reading: "きょおはあしだ",
                    origin_raw: "kyoohaashida",
                    origin_touch_hints: "",
                    applied_prefix: "きょうは",
                },
                AutoTypoCorrectionStrength::Standard,
                &config,
            ) {
                CorrectionOutcome::Suggestion {
                    suggestion,
                    auto_apply,
                    ..
                } => {
                    assert_eq!(suggestion.surface, "きょうはあした");
                    assert!(auto_apply);
                }
                other => panic!("expected 2nd typo suggestion, got {other:?}"),
            },
        );

        // 5b. Trailing 2nd typo detected via alt_reading on confirmed prefix.
        let trail_replies_b = Arc::new(Mutex::new(vec![
            Some(
                json!({"observed": "きょおはあしだ", "reading": "きょうはあしだ", "alt_reading": "きょおはあした", "gain": 88.0}),
            ),
            Some(json!({"observed": "きょうはあしだ", "reading": "きょうはあした", "gain": 92.0})),
        ]));
        runtime::with_backend(
            Box::new(SeqBackend {
                calls: Arc::new(Mutex::new(Vec::new())),
                replies: trail_replies_b,
            }),
            || match suggest_auto_refinement(
                "",
                "きょうはあしだ",
                "今日はあしだ",
                "",
                "",
                "qwerty",
                &AutoRefinementContext {
                    origin_reading: "きょおはあしだ",
                    origin_raw: "kyoohaashida",
                    origin_touch_hints: "",
                    applied_prefix: "きょうは",
                },
                AutoTypoCorrectionStrength::Standard,
                &config,
            ) {
                CorrectionOutcome::Suggestion {
                    suggestion,
                    auto_apply,
                    ..
                } => {
                    assert_eq!(suggestion.surface, "きょうはあした");
                    assert!(auto_apply);
                }
                other => panic!("expected 2nd typo via alt_reading, got {other:?}"),
            },
        );
    }

    #[test]
    fn unified_suggest_composition_outcome_handles_initial_and_refinement() {
        let config = AiAssistConfig {
            enabled: true,
            corrector_port: 0,
            ..Default::default()
        };
        let initial = suggest_composition_outcome(
            "",
            "おkせり",
            "おkせり",
            "okseri",
            "",
            "",
            None,
            AutoTypoCorrectionStrength::Standard,
            &config,
        );
        match initial {
            CorrectionOutcome::Suggestion {
                suggestion,
                auto_apply,
                ..
            } => {
                assert_eq!(suggestion.surface, "おかえり");
                assert!(auto_apply);
            }
            other => panic!("expected initial suggestion, got {other:?}"),
        }

        let revert = suggest_composition_outcome(
            "",
            "しゅうてんします",
            "終点します",
            "しゅうてんshimasu",
            "",
            "",
            Some(AutoRefinementContext {
                origin_reading: "しゅてんします",
                origin_raw: "shutenshimasu",
                origin_touch_hints: "",
                applied_prefix: "しゅうてん",
            }),
            AutoTypoCorrectionStrength::Standard,
            &config,
        );
        assert_eq!(revert, CorrectionOutcome::None);

        // When the native channel worker responds with no candidate (Some(None)),
        // suggest_composition_outcome must still fall back to deterministic heuristics
        // without calling the worker a second time (matching legacy suggest_windows_composition).
        struct EmptyWorker(std::sync::Arc<std::sync::atomic::AtomicUsize>);
        impl runtime::CompletionBackend for EmptyWorker {
            fn allow_native_worker(&self) -> bool {
                true
            }
            fn wait_for_native_worker(&self) -> bool {
                true
            }
            fn complete(&self, _: u16, _: &str, _: &Value, _: u64) -> Option<Value> {
                None
            }
            fn keyboard_repair_with_hints(
                &self,
                _raw: &str,
                input: &str,
                _context: &str,
                _touch_hints: &str,
                _input_mode: &str,
                _timeout_ms: u64,
            ) -> Option<Option<Value>> {
                self.0.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                Some(Some(json!({"observed": input})))
            }
        }
        let calls = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let worker_config = AiAssistConfig {
            enabled: true,
            corrector_port: runtime::PREDICTION_SERVER_PORT,
            ..Default::default()
        };
        runtime::with_backend(Box::new(EmptyWorker(calls.clone())), || {
            let outcome = suggest_composition_outcome(
                "",
                "おつくれさまでした",
                "おつくれさまでした",
                "otukuresamadeshita",
                "",
                "",
                None,
                AutoTypoCorrectionStrength::Standard,
                &worker_config,
            );
            match outcome {
                CorrectionOutcome::Suggestion { suggestion, .. } => {
                    assert_eq!(suggestion.surface, "おつかれさまでした");
                }
                other => panic!("expected heuristic fallback suggestion, got {other:?}"),
            }
        });
        assert_eq!(calls.load(std::sync::atomic::Ordering::SeqCst), 1);
    }

    #[test]
    fn english_display_word_applies_canonical_casing_and_preserves_user_case() {
        assert_eq!(english_display_word("android"), "Android");
        assert_eq!(english_display_word("github"), "GitHub");
        assert_eq!(english_display_word("google"), "Google");
        assert_eq!(english_display_word("typescript"), "TypeScript");
        assert_eq!(english_display_word("push"), "push");
        assert_eq!(english_display_word("MyAPI"), "MyAPI");
    }

    #[test]
    fn extract_english_spans_handles_mixed_japanese_and_english_compositions() {
        assert_eq!(
            extract_english_spans("androidde"),
            Some(vec![
                MixedSegment::English("Android".into()),
                MixedSegment::Japanese("で".into()),
            ])
        );
        assert_eq!(
            extract_english_spans("kyouhaandroid"),
            Some(vec![
                MixedSegment::Japanese("きょうは".into()),
                MixedSegment::English("Android".into()),
            ])
        );
        assert_eq!(
            extract_english_spans("kyouhaandroidwotsukau"),
            Some(vec![
                MixedSegment::Japanese("きょうは".into()),
                MixedSegment::English("Android".into()),
                MixedSegment::Japanese("をつかう".into()),
            ])
        );
        // Must prefer `Google` + `でけんさく` over `googled` + `えけんさく`
        assert_eq!(
            extract_english_spans("googledekensaku"),
            Some(vec![
                MixedSegment::English("Google".into()),
                MixedSegment::Japanese("でけんさく".into()),
            ])
        );
        // Must prefer `test` + `した` over `tests` + `ひた`
        assert_eq!(
            extract_english_spans("testshita"),
            Some(vec![
                MixedSegment::English("test".into()),
                MixedSegment::Japanese("した".into()),
            ])
        );
        // Must prefer `build` + `する` over `builds` + `うる`
        assert_eq!(
            extract_english_spans("buildsuru"),
            Some(vec![
                MixedSegment::English("build".into()),
                MixedSegment::Japanese("する".into()),
            ])
        );
        // 2-span mixed composition: `GitHubにpushした`
        assert_eq!(
            extract_english_spans("githubnipushshita"),
            Some(vec![
                MixedSegment::English("GitHub".into()),
                MixedSegment::Japanese("に".into()),
                MixedSegment::English("push".into()),
                MixedSegment::Japanese("した".into()),
            ])
        );
        // 3-letter tech acronym embedded (anchored by floating ASCII)
        assert_eq!(
            extract_english_spans("urlwotsukau"),
            Some(vec![
                MixedSegment::English("URL".into()),
                MixedSegment::Japanese("をつかう".into()),
            ])
        );
        // Pure Japanese & Japanese typos without valid English spans return None
        assert_eq!(extract_english_spans("kyouhaiitenki"), None);
        assert_eq!(extract_english_spans("henkasnn"), None);
        assert_eq!(extract_english_spans("shimbashi"), None);
        assert_eq!(extract_english_spans("gorenrakumace"), None);
        assert_eq!(extract_english_spans("aratametegorenrakushmiasu"), None);
        assert_eq!(extract_english_spans("gijirokuwookrimasu"), None);
        // Standalone English word is handled by standalone path, not span extractor
        assert_eq!(extract_english_spans("android"), None);
    }

    #[test]
    fn suggest_composition_outcome_promotes_standalone_and_mixed_english_with_trailing_consonant() {
        let config = AiAssistConfig {
            enabled: true,
            corrector_port: 0,
            engine: "embedded".into(),
            ..AiAssistConfig::default()
        };
        // Standalone trailing-consonant English word with mid-word floating ASCII
        match suggest_composition_outcome(
            "",
            "あんdろいd",
            "あんdろいd",
            "android",
            "",
            "qwerty",
            None,
            AutoTypoCorrectionStrength::Standard,
            &config,
        ) {
            CorrectionOutcome::EnglishCandidate { primary, .. } => {
                assert_eq!(primary, Some("Android".into()));
            }
            other => panic!("unexpected outcome: {other:?}"),
        }
        // Continuing to type particle after English word keeps it promoted
        assert_eq!(
            suggest_composition_outcome(
                "",
                "あんdろいdで",
                "あんdろいdで",
                "androidde",
                "",
                "qwerty",
                None,
                AutoTypoCorrectionStrength::Standard,
                &config,
            ),
            CorrectionOutcome::EnglishCandidate {
                primary: Some("Androidで".into()),
                secondary: vec![],
            }
        );
        // Mixed Japanese + trailing-consonant English word
        match suggest_composition_outcome(
            "",
            "きょうはあんdろいd",
            "今日はあんdろいd",
            "kyouhaandroid",
            "",
            "qwerty",
            None,
            AutoTypoCorrectionStrength::Standard,
            &config,
        ) {
            CorrectionOutcome::EnglishCandidate { primary, .. } => {
                assert_eq!(primary, Some("きょうはAndroid".into()));
            }
            other => panic!("unexpected outcome: {other:?}"),
        }
        // Non-English trailing consonant must NOT trigger correction
        assert_eq!(
            suggest_composition_outcome(
                "",
                "かんg",
                "かんg",
                "kang",
                "",
                "qwerty",
                None,
                AutoTypoCorrectionStrength::Standard,
                &config,
            ),
            CorrectionOutcome::None
        );
    }

    #[test]
    fn english_tier2_and_completions_follow_rank_rules() {
        let config = AiAssistConfig {
            enabled: true,
            corrector_port: 0,
            engine: "embedded".into(),
            ..AiAssistConfig::default()
        };
        assert_eq!(
            suggest_composition_outcome(
                "",
                "ようつべ",
                "ようつべ",
                "youtube",
                "",
                "qwerty",
                None,
                AutoTypoCorrectionStrength::Standard,
                &config,
            ),
            CorrectionOutcome::EnglishCandidate {
                primary: None,
                secondary: vec!["YouTube".into()],
            }
        );
        assert_eq!(
            suggest_composition_outcome(
                "",
                "すし",
                "寿司",
                "sushi",
                "",
                "qwerty",
                None,
                AutoTypoCorrectionStrength::Standard,
                &config,
            ),
            CorrectionOutcome::EnglishCandidate {
                primary: None,
                secondary: vec!["sushi".into()],
            }
        );
        match suggest_composition_outcome(
            "",
            "でゔぇぉp",
            "でゔぇぉp",
            "develop",
            "",
            "qwerty",
            None,
            AutoTypoCorrectionStrength::Standard,
            &config,
        ) {
            CorrectionOutcome::EnglishCandidate { primary, secondary } => {
                assert_eq!(primary, Some("develop".into()));
                assert!(
                    !secondary.is_empty(),
                    "expected completions for Tier 1 stem `develop`"
                );
            }
            other => panic!("unexpected outcome: {other:?}"),
        }
        match suggest_composition_outcome(
            "",
            "きょうはでゔぇぉp",
            "今日はでゔぇぉp",
            "kyouhadevelop",
            "",
            "qwerty",
            None,
            AutoTypoCorrectionStrength::Standard,
            &config,
        ) {
            CorrectionOutcome::EnglishCandidate { primary, secondary } => {
                assert_eq!(primary, Some("きょうはdevelop".into()));
                assert!(
                    secondary.iter().all(|s| s.starts_with("きょうはdevelop")),
                    "unexpected mixed completions: {secondary:?}"
                );
                assert!(!secondary.is_empty());
            }
            other => panic!("unexpected outcome: {other:?}"),
        }
        match suggest_composition_outcome(
            "",
            "いmぷぇm",
            "いmぷぇm",
            "implem",
            "",
            "qwerty",
            None,
            AutoTypoCorrectionStrength::Standard,
            &config,
        ) {
            CorrectionOutcome::EnglishCandidate { primary, secondary } => {
                assert!(primary
                    .as_deref()
                    .is_some_and(|p| p.starts_with("implement")));
                assert!(!secondary.is_empty());
            }
            other => panic!("unexpected outcome: {other:?}"),
        }
    }

    #[test]
    fn english_fallback_respects_config_toggle() {
        let disabled = AiAssistConfig {
            enabled: true,
            corrector_port: 0,
            engine: "embedded".into(),
            english_fallback_enabled: false,
            ..AiAssistConfig::default()
        };
        assert_eq!(
            suggest_composition_outcome(
                "",
                "あんdろいd",
                "あんdろいd",
                "android",
                "",
                "qwerty",
                None,
                AutoTypoCorrectionStrength::Standard,
                &disabled,
            ),
            CorrectionOutcome::None
        );
        assert_eq!(
            suggest_composition_outcome(
                "",
                "あんdろいdで",
                "あんdろいdで",
                "androidde",
                "",
                "qwerty",
                None,
                AutoTypoCorrectionStrength::Standard,
                &disabled,
            ),
            CorrectionOutcome::None
        );
        assert_eq!(
            suggest_composition_outcome(
                "",
                "ようつべ",
                "ようつべ",
                "youtube",
                "",
                "qwerty",
                None,
                AutoTypoCorrectionStrength::Standard,
                &disabled,
            ),
            CorrectionOutcome::None
        );
    }
}
