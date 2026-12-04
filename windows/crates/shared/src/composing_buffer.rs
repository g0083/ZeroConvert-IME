//! Unified composing buffer (`ComposingBuffer`) shared between Windows and Android.
//!
//! Single source of truth for:
//! - Ordered `InputElement` sequence (`Char(char) | Separator` x `Roman2Kana | Direct | Frozen`)
//! - AzooKey-compatible romaji-to-kana expansion (`convert_target`)
//! - Cursor-aware insertion, backward/forward deletion, cursor movement, and `prefix_complete`
//! - Boundary rules (automatic `CompositionSeparator` on terminal `n` + `Direct` input)
//! - Typo correction snapshot, chained refinement origin preservation, and differential revert

use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::OnceLock;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[repr(i32)]
pub enum InputStyle {
    Roman2Kana = 0,
    Direct = 1,
    Frozen = 2,
}

impl InputStyle {
    pub const fn as_i32(self) -> i32 {
        self as i32
    }

    pub const fn from_i32(value: i32) -> Option<Self> {
        match value {
            0 => Some(Self::Roman2Kana),
            1 => Some(Self::Direct),
            2 => Some(Self::Frozen),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum InputPiece {
    Char(char),
    Separator,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct InputElement {
    pub piece: InputPiece,
    pub style: InputStyle,
}

impl InputElement {
    pub const fn character(ch: char, style: InputStyle) -> Self {
        Self {
            piece: InputPiece::Char(ch),
            style,
        }
    }

    pub const fn separator(style: InputStyle) -> Self {
        Self {
            piece: InputPiece::Separator,
            style,
        }
    }
}

/// Snapshot captured when applying a typo correction so the user (or automatic
/// refinement/revert) can restore the original pre-correction elements even after
/// typing additional characters or receiving a second chained correction.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TypoCorrectionSnapshot {
    pub original_buffer: ComposingBuffer,
    pub original_prefix_elements: Vec<InputElement>,
    pub original_prefix_cursor: usize,
    pub applied_surface: String,
    pub applied_prefix_elements: Vec<InputElement>,
    pub refined: bool,
}

/// Result of reconstructing the pre-correction buffer with any user-typed
/// trailing elements preserved alongside their original `InputStyle`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DifferentialRevertResult {
    pub buffer: ComposingBuffer,
    pub original_prefix_char_count: usize,
    pub applied_prefix_char_count: usize,
    pub trailing_char_count: usize,
}

/// Unified composing text buffer.
///
/// `cursor` is a Unicode scalar (`char`) offset in `0..=convert_target.chars().count()`.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct ComposingBuffer {
    elements: Vec<InputElement>,
    convert_target: String,
    cursor: usize,
}

impl ComposingBuffer {
    pub fn new() -> Self {
        Self::default()
    }

    /// Rebuilds a `ComposingBuffer` from an explicit element slice and optional
    /// scalar cursor position (`None` places the cursor at the end).
    pub fn from_elements(elements: Vec<InputElement>, cursor: Option<usize>) -> Self {
        let convert_target = expand_elements(&elements);
        let len = convert_target.chars().count();
        let clamped_cursor = cursor.map_or(len, |c| c.min(len));
        Self {
            elements,
            convert_target,
            cursor: clamped_cursor,
        }
    }

    pub fn elements(&self) -> &[InputElement] {
        &self.elements
    }

    pub fn convert_target(&self) -> &str {
        &self.convert_target
    }

    pub fn convert_target_len(&self) -> usize {
        self.convert_target.chars().count()
    }

    pub fn convert_target_utf16_len(&self) -> usize {
        self.convert_target.encode_utf16().count()
    }

    pub fn cursor(&self) -> usize {
        self.cursor
    }

    pub fn cursor_utf16(&self) -> usize {
        scalar_to_utf16_offset(&self.convert_target, self.cursor)
    }

    pub fn is_empty(&self) -> bool {
        self.convert_target.is_empty() && self.elements.is_empty()
    }

    pub fn is_at_start(&self) -> bool {
        self.cursor == 0
    }

    pub fn is_at_end(&self) -> bool {
        self.cursor == self.convert_target_len()
    }

    pub fn convert_target_before_cursor(&self) -> &str {
        let byte_idx = scalar_to_byte_offset(&self.convert_target, self.cursor);
        &self.convert_target[..byte_idx]
    }

    pub fn convert_target_after_cursor(&self) -> &str {
        let byte_idx = scalar_to_byte_offset(&self.convert_target, self.cursor);
        &self.convert_target[byte_idx..]
    }

    /// Number of `InputPiece::Char(_)` elements in the buffer (used by Android
    /// to keep per-key touch bias arrays aligned with character pieces).
    pub fn char_piece_count(&self) -> usize {
        count_char_pieces(&self.elements)
    }

    /// True when the buffer has at least one `Char` element and every `Char`
    /// element uses `InputStyle::Direct` (e.g. 12-key flick/toggle kana input).
    pub fn is_all_direct(&self) -> bool {
        let mut has_char = false;
        for elem in &self.elements {
            if matches!(elem.piece, InputPiece::Char(_)) {
                has_char = true;
                if elem.style != InputStyle::Direct {
                    return false;
                }
            }
        }
        has_char
    }

    /// Canonical raw input string (all `Char` pieces in order, excluding separators),
    /// matching Swift `GetRawInput()`.
    pub fn raw_input(&self) -> String {
        let mut out = String::with_capacity(self.elements.len());
        for elem in &self.elements {
            if let InputPiece::Char(ch) = elem.piece {
                out.push(ch);
            }
        }
        out
    }

    /// Returns pure lowercase ASCII romaji (plus `-`/`ー`) when the cursor is at
    /// the end and all `Char` pieces are `Roman2Kana` romaji characters.
    ///
    /// Restores single `'n'` + `Separator` + `[aiueoyn]` back to `"nn"` so
    /// downstream typo/prediction models see unambiguous romaji.
    pub fn raw_romaji_if_pure_at_end(&self) -> Option<String> {
        if !self.is_at_end() {
            return None;
        }
        let mut out = String::new();
        let mut had_char = false;
        for (idx, elem) in self.elements.iter().enumerate() {
            match elem.piece {
                InputPiece::Separator => {
                    let prev_is_single_n = idx > 0
                        && matches!(
                            self.elements[idx - 1],
                            InputElement {
                                piece: InputPiece::Char('n'),
                                style: InputStyle::Roman2Kana
                            }
                        )
                        && !(idx >= 2
                            && matches!(
                                self.elements[idx - 2],
                                InputElement {
                                    piece: InputPiece::Char('n'),
                                    style: InputStyle::Roman2Kana
                                }
                            ));
                    let next_char = self.elements[idx + 1..].iter().find_map(|e| match e.piece {
                        InputPiece::Char(c) => Some(c),
                        InputPiece::Separator => None,
                    });
                    if prev_is_single_n
                        && matches!(next_char, Some('a' | 'i' | 'u' | 'e' | 'o' | 'y' | 'n'))
                    {
                        out.push('n');
                    }
                }
                InputPiece::Char(ch) => {
                    if elem.style != InputStyle::Roman2Kana {
                        return None;
                    }
                    let is_romaji_char = ch.is_ascii_lowercase() || ch == '-' || ch == 'ー';
                    if !is_romaji_char {
                        return None;
                    }
                    had_char = true;
                    out.push(ch);
                }
            }
        }
        if had_char {
            Some(out)
        } else {
            None
        }
    }

    pub fn clear(&mut self) {
        self.elements.clear();
        self.convert_target.clear();
        self.cursor = 0;
    }

    pub fn restore_from(&mut self, snapshot: &ComposingBuffer) {
        self.elements = snapshot.elements.clone();
        self.convert_target = snapshot.convert_target.clone();
        self.cursor = snapshot.cursor;
    }

    /// Inserts `text` at the current cursor position with `style`.
    ///
    /// Boundary rule: when inserting non-empty `InputStyle::Direct` text at the end
    /// immediately after a `Roman2Kana` element whose `convert_target` ends with `'n'`,
    /// automatically inserts `InputElement::separator(InputStyle::Roman2Kana)` so `'n'`
    /// resolves to `'ん'` instead of merging with or being corrupted by the direct char.
    pub fn insert_at_cursor(&mut self, text: &str, style: InputStyle) {
        if text.is_empty() {
            return;
        }
        let mut to_insert = Vec::with_capacity(text.chars().count() + 1);
        if style == InputStyle::Direct
            && self.is_at_end()
            && self.convert_target.ends_with('n')
            && matches!(
                self.elements.last(),
                Some(InputElement {
                    piece: InputPiece::Char(_),
                    style: InputStyle::Roman2Kana
                })
            )
        {
            to_insert.push(InputElement::separator(InputStyle::Roman2Kana));
        }
        for ch in text.chars() {
            to_insert.push(InputElement::character(ch, style));
        }
        self.insert_elements_at_cursor(&to_insert);
    }

    /// Inserts raw `InputElement`s at the current cursor position.
    pub fn insert_elements_at_cursor(&mut self, elements: &[InputElement]) {
        if elements.is_empty() {
            return;
        }
        let input_cursor = self.force_get_input_cursor_position(self.cursor);
        let at_end = self.is_at_end();

        let mut inserted = elements.to_vec();
        if !at_end {
            inserted.push(InputElement::separator(InputStyle::Frozen));
        }

        let mut actual_insert_pos = input_cursor;
        if actual_insert_pos > 0
            && self.elements[actual_insert_pos - 1] == InputElement::separator(InputStyle::Frozen)
        {
            self.elements.remove(actual_insert_pos - 1);
            actual_insert_pos -= 1;
        }

        let before_prefix = expand_elements(&self.elements[..actual_insert_pos]);
        self.elements.splice(
            actual_insert_pos..actual_insert_pos,
            inserted.iter().copied(),
        );
        let after_prefix = expand_elements(&self.elements[..actual_insert_pos + inserted.len()]);

        self.convert_target = expand_elements(&self.elements);

        let before_chars: Vec<char> = before_prefix.chars().collect();
        let after_chars: Vec<char> = after_prefix.chars().collect();
        let common = common_prefix_len(&before_chars, &after_chars);
        let removed_from_prefix = before_chars.len() - common;
        let added_to_prefix = after_chars.len() - common;
        let total_len = self.convert_target_len();
        self.cursor = self
            .cursor
            .saturating_sub(removed_from_prefix)
            .saturating_add(added_to_prefix)
            .min(total_len);
    }

    /// Deletes `count` Unicode scalar characters immediately before the cursor.
    pub fn delete_backward(&mut self, count: usize) {
        if count == 0 || self.cursor == 0 {
            return;
        }
        let actual_count = count.min(self.cursor);
        let left_surface = self.cursor - actual_count;
        let right_surface = self.cursor;

        // Freeze left boundary first so any element count change in the enclosing
        // segment is already reflected when computing right_input.
        let mut left_input = self.force_get_input_cursor_position(left_surface);
        let mut right_input = self.force_get_input_cursor_position(right_surface);

        if left_input > 0
            && self.elements[left_input - 1] == InputElement::separator(InputStyle::Frozen)
        {
            self.elements.remove(left_input - 1);
            left_input -= 1;
            right_input = right_input.saturating_sub(1);
        }

        if left_input < right_input && right_input <= self.elements.len() {
            self.elements.drain(left_input..right_input);
        }

        if left_input > 0 && left_input < self.elements.len() {
            let needs_sep = self.elements[left_input - 1]
                != InputElement::separator(InputStyle::Frozen)
                && self.elements[left_input] != InputElement::separator(InputStyle::Frozen);
            if needs_sep {
                self.elements
                    .insert(left_input, InputElement::separator(InputStyle::Frozen));
            }
        }

        self.convert_target = expand_elements(&self.elements);
        self.cursor = left_surface.min(self.convert_target_len());
    }

    /// Deletes `count` Unicode scalar characters immediately after the cursor.
    pub fn delete_forward(&mut self, count: usize) {
        if count == 0 {
            return;
        }
        let remaining = self.convert_target_len().saturating_sub(self.cursor);
        let actual = count.min(remaining);
        if actual == 0 {
            return;
        }
        self.cursor += actual;
        self.delete_backward(actual);
    }

    /// Moves cursor by `delta` scalar characters. Returns the actual signed movement.
    pub fn move_cursor(&mut self, delta: isize) -> isize {
        let len = self.convert_target_len() as isize;
        let old = self.cursor as isize;
        let next = (old + delta).clamp(0, len);
        self.cursor = next as usize;
        next - old
    }

    /// Sets cursor to an absolute scalar position (clamped to valid range).
    pub fn set_cursor(&mut self, position: usize) -> usize {
        self.cursor = position.min(self.convert_target_len());
        self.cursor
    }

    /// Sets cursor using a UTF-16 code unit offset (snapped to scalar boundary).
    pub fn set_cursor_utf16(&mut self, utf16_offset: usize) -> usize {
        let scalar = utf16_to_scalar_offset(&self.convert_target, utf16_offset);
        self.cursor = scalar;
        self.cursor_utf16()
    }

    /// Commits/removes the first `surface_scalar_count` scalar characters of `convert_target`.
    ///
    /// Matches `ComposingText.kt` / AzooKey invariant: if text remains after prefix
    /// completion and the cursor landed at `0`, the cursor moves to the end of the
    /// remaining text.
    pub fn prefix_complete(&mut self, surface_scalar_count: usize) {
        let total_len = self.convert_target_len();
        let actual_count = surface_scalar_count.min(total_len);
        if actual_count == 0 {
            return;
        }
        let input_idx = self.force_get_input_cursor_position(actual_count);
        self.elements.drain(..input_idx);
        self.convert_target = expand_elements(&self.elements);
        let remaining_len = self.convert_target_len();
        self.cursor = self.cursor.saturating_sub(actual_count).min(remaining_len);
        if self.cursor == 0 && remaining_len > 0 {
            self.cursor = remaining_len;
        }
    }

    /// UTF-16 variant of `prefix_complete` for Android hosts.
    pub fn prefix_complete_utf16(&mut self, surface_utf16_count: usize) {
        let scalar_count = utf16_to_scalar_offset(&self.convert_target, surface_utf16_count);
        self.prefix_complete(scalar_count);
    }

    /// Returns a cloned buffer containing only the elements before the cursor.
    /// May freeze an active boundary segment on `self` if the cursor splits a romaji cluster.
    pub fn prefix_to_cursor(&mut self) -> ComposingBuffer {
        let input_idx = self.force_get_input_cursor_position(self.cursor);
        ComposingBuffer::from_elements(self.elements[..input_idx].to_vec(), None)
    }

    /// Returns independent `(input_index, surface_scalar_index)` boundaries where
    /// romaji-to-kana expansion does not rewrite across the boundary.
    pub fn independent_segment_boundaries(&self) -> Vec<(usize, usize)> {
        compute_independent_boundaries(&self.elements)
    }

    pub fn is_independent_input_boundary(&self, surface_scalar_index: usize) -> bool {
        if surface_scalar_index > self.convert_target_len() {
            return false;
        }
        self.independent_segment_boundaries()
            .iter()
            .any(|&(_, surface_idx)| surface_idx == surface_scalar_index)
    }

    pub fn is_independent_input_boundary_utf16(&self, surface_utf16_index: usize) -> bool {
        let Some(scalar_idx) =
            exact_utf16_to_scalar_offset(&self.convert_target, surface_utf16_index)
        else {
            return false;
        };
        self.is_independent_input_boundary(scalar_idx)
    }

    /// Ensures `target_surface_scalar` falls on an independent element boundary,
    /// freezing the enclosing segment into `InputStyle::Frozen` characters if needed,
    /// and returns the corresponding index into `self.elements`.
    fn force_get_input_cursor_position(&mut self, target_surface_scalar: usize) -> usize {
        let target = target_surface_scalar.min(self.convert_target_len());
        let boundaries = compute_independent_boundaries(&self.elements);
        if let Some(&(input_idx, _)) = boundaries.iter().find(|&&(_, s)| s == target) {
            return input_idx;
        }

        // Find the smallest segment [prev, next] enclosing `target`.
        let mut prev = (0usize, 0usize);
        let mut next = (self.elements.len(), self.convert_target_len());
        for &pair in &boundaries {
            if pair.1 < target {
                prev = pair;
            } else if pair.1 > target {
                next = pair;
                break;
            }
        }

        let segment_chars: Vec<char> = self
            .convert_target
            .chars()
            .skip(prev.1)
            .take(next.1.saturating_sub(prev.1))
            .collect();
        let frozen_elements: Vec<InputElement> = segment_chars
            .iter()
            .map(|&ch| InputElement::character(ch, InputStyle::Frozen))
            .collect();
        self.elements.splice(prev.0..next.0, frozen_elements);
        self.convert_target = expand_elements(&self.elements);

        prev.0 + (target - prev.1)
    }

    // -------------------------------------------------------------------------
    // Unified Typo Correction & Differential Revert API
    // -------------------------------------------------------------------------

    /// Applies a typo correction `surface` to the portion before the cursor
    /// (preserving any suffix after the cursor as `InputStyle::Frozen`).
    ///
    /// When `previous` is `Some(prev)` (chained / refinement auto-correction),
    /// reconstructs the pre-initial origin elements by combining `prev`'s original
    /// prefix with any trailing elements typed after `prev` was applied, so a later
    /// revert always restores the user's true initial input.
    pub fn apply_correction(
        &mut self,
        surface: &str,
        previous: Option<&TypoCorrectionSnapshot>,
        is_refinement: bool,
    ) -> TypoCorrectionSnapshot {
        let original_buffer = self.clone();

        // Preserve original pre-initial prefix if chaining/refining on top of an intact previous correction.
        let (original_prefix_elements, original_prefix_cursor, refined) =
            if let Some(prev) = previous {
                if let Some(reverted) = self.build_differential_revert(prev) {
                    let mut origin = reverted.buffer;
                    let prefix_input_idx = origin.force_get_input_cursor_position(origin.cursor);
                    (
                        origin.elements[..prefix_input_idx].to_vec(),
                        origin.cursor,
                        true,
                    )
                } else {
                    let prefix_input_idx = self.force_get_input_cursor_position(self.cursor);
                    (
                        self.elements[..prefix_input_idx].to_vec(),
                        self.cursor,
                        is_refinement,
                    )
                }
            } else {
                let prefix_input_idx = self.force_get_input_cursor_position(self.cursor);
                (
                    self.elements[..prefix_input_idx].to_vec(),
                    self.cursor,
                    is_refinement,
                )
            };

        let suffix_text = self.convert_target_after_cursor().to_string();

        self.clear();
        self.insert_at_cursor(surface, InputStyle::Direct);
        let applied_prefix_elements = self.elements.clone();
        let applied_cursor = self.cursor;

        if !suffix_text.is_empty() {
            self.insert_at_cursor(&suffix_text, InputStyle::Frozen);
            self.set_cursor(applied_cursor);
        }

        TypoCorrectionSnapshot {
            original_buffer,
            original_prefix_elements,
            original_prefix_cursor,
            applied_surface: surface.to_string(),
            applied_prefix_elements,
            refined,
        }
    }

    /// Returns true if the buffer still starts with the exact elements produced
    /// by `snapshot` and the cursor has not moved inside the corrected prefix.
    pub fn has_intact_applied_prefix(&self, snapshot: &TypoCorrectionSnapshot) -> bool {
        let applied_scalar_len = snapshot.applied_surface.chars().count();
        self.convert_target.starts_with(&snapshot.applied_surface)
            && self.cursor >= applied_scalar_len
            && self.elements.len() >= snapshot.applied_prefix_elements.len()
            && self.elements[..snapshot.applied_prefix_elements.len()]
                == snapshot.applied_prefix_elements[..]
    }

    /// Builds the reverted buffer by replacing the intact applied prefix with
    /// `snapshot.original_prefix_elements` while preserving all trailing elements
    /// and their exact `InputStyle`s (inserting a `Frozen` separator at the join
    /// boundary if both sides are `Roman2Kana`).
    pub fn build_differential_revert(
        &self,
        snapshot: &TypoCorrectionSnapshot,
    ) -> Option<DifferentialRevertResult> {
        if !self.has_intact_applied_prefix(snapshot) {
            return None;
        }
        let trailing = &self.elements[snapshot.applied_prefix_elements.len()..];
        let mut combined =
            Vec::with_capacity(snapshot.original_prefix_elements.len() + trailing.len() + 1);
        combined.extend_from_slice(&snapshot.original_prefix_elements);

        let needs_separator = matches!(
            (
                snapshot.original_prefix_elements.last().map(|e| e.style),
                trailing.first().map(|e| e.style),
            ),
            (Some(InputStyle::Roman2Kana), Some(InputStyle::Roman2Kana))
        );
        if needs_separator {
            combined.push(InputElement::separator(InputStyle::Frozen));
        }
        combined.extend_from_slice(trailing);

        let applied_scalar_len = snapshot.applied_surface.chars().count();
        let trailing_cursor_offset = self.cursor.saturating_sub(applied_scalar_len);
        let new_cursor = snapshot.original_prefix_cursor + trailing_cursor_offset;
        let buffer = ComposingBuffer::from_elements(combined, Some(new_cursor));

        Some(DifferentialRevertResult {
            buffer,
            original_prefix_char_count: count_char_pieces(&snapshot.original_prefix_elements),
            applied_prefix_char_count: count_char_pieces(&snapshot.applied_prefix_elements),
            trailing_char_count: count_char_pieces(trailing),
        })
    }

    /// Reverts an applied typo correction in place.
    ///
    /// - If `!edited_after_apply && !snapshot.refined`, restores `snapshot.original_buffer`.
    /// - Otherwise performs differential revert via `build_differential_revert`.
    pub fn revert_correction(
        &mut self,
        snapshot: &TypoCorrectionSnapshot,
        edited_after_apply: bool,
    ) -> bool {
        if !edited_after_apply && !snapshot.refined {
            self.restore_from(&snapshot.original_buffer);
            return true;
        }
        if let Some(reverted) = self.build_differential_revert(snapshot) {
            *self = reverted.buffer;
            return true;
        }
        false
    }
}

// =============================================================================
// Internal Helpers & Romaji-to-Kana Engine
// =============================================================================

fn count_char_pieces(elements: &[InputElement]) -> usize {
    elements
        .iter()
        .filter(|e| matches!(e.piece, InputPiece::Char(_)))
        .count()
}

fn common_prefix_len(a: &[char], b: &[char]) -> usize {
    a.iter().zip(b.iter()).take_while(|(x, y)| x == y).count()
}

fn scalar_to_byte_offset(s: &str, scalar_index: usize) -> usize {
    s.char_indices()
        .nth(scalar_index)
        .map_or(s.len(), |(byte_idx, _)| byte_idx)
}

fn scalar_to_utf16_offset(s: &str, scalar_index: usize) -> usize {
    s.chars().take(scalar_index).map(|c| c.len_utf16()).sum()
}

fn utf16_to_scalar_offset(s: &str, utf16_offset: usize) -> usize {
    let mut acc_utf16 = 0usize;
    let mut scalar_idx = 0usize;
    for ch in s.chars() {
        let w = ch.len_utf16();
        if acc_utf16 + w > utf16_offset {
            break;
        }
        acc_utf16 += w;
        scalar_idx += 1;
    }
    scalar_idx
}

fn exact_utf16_to_scalar_offset(s: &str, utf16_offset: usize) -> Option<usize> {
    let mut acc_utf16 = 0usize;
    let mut scalar_idx = 0usize;
    for ch in s.chars() {
        if acc_utf16 == utf16_offset {
            return Some(scalar_idx);
        }
        let w = ch.len_utf16();
        if acc_utf16 + w > utf16_offset {
            return None; // Mid-surrogate-pair
        }
        acc_utf16 += w;
        scalar_idx += 1;
    }
    if acc_utf16 == utf16_offset {
        Some(scalar_idx)
    } else {
        None
    }
}

fn expand_elements(elements: &[InputElement]) -> String {
    let table = default_roman_to_kana_table();
    let mut out = String::new();
    let mut current_style: Option<InputStyle> = None;
    let mut run_buf: Vec<char> = Vec::new();

    for elem in elements {
        if current_style != Some(elem.style) {
            for ch in run_buf.drain(..) {
                out.push(ch);
            }
            current_style = Some(elem.style);
        }
        match elem.style {
            InputStyle::Roman2Kana => {
                table.apply(&mut run_buf, elem.piece);
            }
            InputStyle::Direct | InputStyle::Frozen => {
                if let InputPiece::Char(ch) = elem.piece {
                    run_buf.push(ch);
                }
            }
        }
    }
    for ch in run_buf {
        out.push(ch);
    }
    out
}

fn compute_independent_boundaries(elements: &[InputElement]) -> Vec<(usize, usize)> {
    let table = default_roman_to_kana_table();
    let mut boundaries = vec![(0usize, 0usize)];
    let mut committed_surface_len = 0usize;
    let mut current_style: Option<InputStyle> = None;
    let mut run_buf: Vec<char> = Vec::new();

    for (idx, elem) in elements.iter().enumerate() {
        let deleted = if current_style != Some(elem.style) {
            committed_surface_len += run_buf.len();
            run_buf.clear();
            current_style = Some(elem.style);
            match elem.style {
                InputStyle::Roman2Kana => table.apply(&mut run_buf, elem.piece),
                InputStyle::Direct | InputStyle::Frozen => {
                    if let InputPiece::Char(ch) = elem.piece {
                        run_buf.push(ch);
                    }
                    0
                }
            }
        } else {
            match elem.style {
                InputStyle::Roman2Kana => table.apply(&mut run_buf, elem.piece),
                InputStyle::Direct | InputStyle::Frozen => {
                    if let InputPiece::Char(ch) = elem.piece {
                        run_buf.push(ch);
                    }
                    0
                }
            }
        };

        let surface_after = committed_surface_len + run_buf.len();
        if deleted > 0 {
            let cut_surface = surface_after.saturating_sub(0);
            // Any prior boundary that fell inside the deleted suffix of `run_buf` is no longer independent.
            // Specifically, the pre-deletion end of `run_buf` was `prev_surface`, so the intact prefix ends at `prev_surface - deleted`.
            let intact_limit = boundaries
                .last()
                .map_or(0, |&(_, s)| s.saturating_sub(deleted));
            while let Some(&(_, s)) = boundaries.last() {
                if s > intact_limit {
                    boundaries.pop();
                } else {
                    break;
                }
            }
            let _ = cut_surface;
        }
        boundaries.push((idx + 1, surface_after));
    }

    boundaries
}

// -----------------------------------------------------------------------------
// Reverse-Trie InputTable (exact port of AzooKey / DefaultRomanToKana.kt)
// -----------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum KeyElement {
    Piece(InputPiece),
    Any1,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ValueElement {
    Char(char),
    Any1,
}

#[derive(Default)]
struct TrieNode {
    output: Option<Vec<ValueElement>>,
    char_children: HashMap<char, TrieNode>,
    separator_child: Option<Box<TrieNode>>,
    any1_child: Option<Box<TrieNode>>,
}

impl TrieNode {
    fn insert_reversed(&mut self, reversed_key: &[KeyElement], output: Vec<ValueElement>) {
        if let Some((&head, rest)) = reversed_key.split_first() {
            match head {
                KeyElement::Any1 => {
                    self.any1_child
                        .get_or_insert_with(|| Box::new(TrieNode::default()))
                        .insert_reversed(rest, output);
                }
                KeyElement::Piece(InputPiece::Char(ch)) => {
                    self.char_children
                        .entry(ch)
                        .or_default()
                        .insert_reversed(rest, output);
                }
                KeyElement::Piece(InputPiece::Separator) => {
                    self.separator_child
                        .get_or_insert_with(|| Box::new(TrieNode::default()))
                        .insert_reversed(rest, output);
                }
            }
        } else {
            self.output = Some(output);
        }
    }

    fn resolve_output(&self, resolved_any1: Option<InputPiece>) -> Option<Vec<char>> {
        let out = self.output.as_ref()?;
        let mut result = Vec::with_capacity(out.len());
        for &elem in out {
            match elem {
                ValueElement::Char(ch) => result.push(ch),
                ValueElement::Any1 => match resolved_any1 {
                    Some(InputPiece::Char(ch)) => result.push(ch),
                    _ => return None,
                },
            }
        }
        Some(result)
    }
}

struct InputTable {
    root: TrieNode,
    max_key_len: usize,
}

struct MatchState<'a> {
    node: &'a TrieNode,
    resolved_any1: Option<InputPiece>,
    depth: usize,
    any1_count: usize,
}

impl InputTable {
    fn new(rules: Vec<(Vec<KeyElement>, Vec<ValueElement>)>) -> Self {
        let mut root = TrieNode::default();
        let mut max_key_len = 0usize;
        for (mut key, value) in rules {
            if key.len() > max_key_len {
                max_key_len = key.len();
            }
            key.reverse();
            root.insert_reversed(&key, value);
        }
        Self { root, max_key_len }
    }

    fn is_better(cand_depth: usize, cand_any1: usize, best: Option<&MatchState<'_>>) -> bool {
        match best {
            None => true,
            Some(b) => cand_depth > b.depth || (cand_depth == b.depth && cand_any1 < b.any1_count),
        }
    }

    fn match_greedy(&self, buffer: &[char], added: InputPiece) -> Option<MatchState<'_>> {
        let mut stack = vec![MatchState {
            node: &self.root,
            resolved_any1: None,
            depth: 0,
            any1_count: 0,
        }];
        let mut best: Option<MatchState<'_>> = None;

        while let Some(top) = stack.pop() {
            if top.depth >= self.max_key_len {
                continue;
            }
            let piece = if top.depth == 0 {
                added
            } else {
                let Some(idx) = buffer.len().checked_sub(top.depth) else {
                    continue;
                };
                InputPiece::Char(buffer[idx])
            };

            // 1. Concrete edge
            let concrete_next = match piece {
                InputPiece::Char(ch) => top.node.char_children.get(&ch),
                InputPiece::Separator => top.node.separator_child.as_deref(),
            };
            if let Some(next) = concrete_next {
                let next_depth = top.depth + 1;
                if next.output.is_some()
                    && Self::is_better(next_depth, top.any1_count, best.as_ref())
                {
                    best = Some(MatchState {
                        node: next,
                        resolved_any1: top.resolved_any1,
                        depth: next_depth,
                        any1_count: top.any1_count,
                    });
                }
                stack.push(MatchState {
                    node: next,
                    resolved_any1: top.resolved_any1,
                    depth: next_depth,
                    any1_count: top.any1_count,
                });
            }

            // 2. Any1 wildcard edge
            if let Some(next_any) = top.node.any1_child.as_deref() {
                let compatible = top.resolved_any1.is_none() || top.resolved_any1 == Some(piece);
                if compatible {
                    let next_any1 = top.resolved_any1.or(Some(piece));
                    let next_depth = top.depth + 1;
                    let next_any1_count = top.any1_count + 1;
                    if next_any.output.is_some()
                        && Self::is_better(next_depth, next_any1_count, best.as_ref())
                    {
                        best = Some(MatchState {
                            node: next_any,
                            resolved_any1: next_any1,
                            depth: next_depth,
                            any1_count: next_any1_count,
                        });
                    }
                    stack.push(MatchState {
                        node: next_any,
                        resolved_any1: next_any1,
                        depth: next_depth,
                        any1_count: next_any1_count,
                    });
                }
            }
        }
        best
    }

    /// Mutates `buffer` with `added`, returning the number of trailing characters
    /// deleted from `buffer` before appending the matched output.
    fn apply(&self, buffer: &mut Vec<char>, added: InputPiece) -> usize {
        if let Some(best) = self.match_greedy(buffer, added) {
            if let Some(output) = best.node.resolve_output(best.resolved_any1) {
                let remove_count = best.depth.saturating_sub(1);
                let new_len = buffer.len().saturating_sub(remove_count);
                buffer.truncate(new_len);
                buffer.extend(output);
                return remove_count;
            }
        }
        match added {
            InputPiece::Char(ch) => {
                buffer.push(ch);
                0
            }
            InputPiece::Separator => 0,
        }
    }
}

fn default_roman_to_kana_table() -> &'static InputTable {
    static TABLE: OnceLock<InputTable> = OnceLock::new();
    TABLE.get_or_init(|| {
        const PAIRS: &[(&str, &str)] = &[
            ("a", "あ"),
            ("xa", "ぁ"),
            ("la", "ぁ"),
            ("i", "い"),
            ("xi", "ぃ"),
            ("li", "ぃ"),
            ("u", "う"),
            ("wu", "う"),
            ("vu", "ゔ"),
            ("xu", "ぅ"),
            ("lu", "ぅ"),
            ("e", "え"),
            ("xe", "ぇ"),
            ("le", "ぇ"),
            ("o", "お"),
            ("xo", "ぉ"),
            ("lo", "ぉ"),
            ("ka", "か"),
            ("ca", "か"),
            ("ga", "が"),
            ("xka", "ゕ"),
            ("lka", "ゕ"),
            ("ki", "き"),
            ("gi", "ぎ"),
            ("ku", "く"),
            ("cu", "く"),
            ("gu", "ぐ"),
            ("ke", "け"),
            ("ge", "げ"),
            ("xke", "ゖ"),
            ("lke", "ゖ"),
            ("ko", "こ"),
            ("co", "こ"),
            ("go", "ご"),
            ("sa", "さ"),
            ("za", "ざ"),
            ("si", "し"),
            ("ci", "し"),
            ("shi", "し"),
            ("zi", "じ"),
            ("ji", "じ"),
            ("su", "す"),
            ("zu", "ず"),
            ("se", "せ"),
            ("ce", "せ"),
            ("ze", "ぜ"),
            ("so", "そ"),
            ("zo", "ぞ"),
            ("ta", "た"),
            ("da", "だ"),
            ("ti", "ち"),
            ("chi", "ち"),
            ("di", "ぢ"),
            ("tu", "つ"),
            ("tsu", "つ"),
            ("xtu", "っ"),
            ("ltu", "っ"),
            ("xtsu", "っ"),
            ("ltsu", "っ"),
            ("du", "づ"),
            ("te", "て"),
            ("de", "で"),
            ("to", "と"),
            ("do", "ど"),
            ("na", "な"),
            ("ni", "に"),
            ("nu", "ぬ"),
            ("ne", "ね"),
            ("no", "の"),
            ("ha", "は"),
            ("ba", "ば"),
            ("pa", "ぱ"),
            ("hi", "ひ"),
            ("bi", "び"),
            ("pi", "ぴ"),
            ("hu", "ふ"),
            ("fu", "ふ"),
            ("bu", "ぶ"),
            ("pu", "ぷ"),
            ("he", "へ"),
            ("be", "べ"),
            ("pe", "ぺ"),
            ("ho", "ほ"),
            ("bo", "ぼ"),
            ("po", "ぽ"),
            ("ma", "ま"),
            ("mi", "み"),
            ("mu", "む"),
            ("me", "め"),
            ("mo", "も"),
            ("ya", "や"),
            ("xya", "ゃ"),
            ("lya", "ゃ"),
            ("yu", "ゆ"),
            ("xyu", "ゅ"),
            ("lyu", "ゅ"),
            ("yo", "よ"),
            ("xyo", "ょ"),
            ("lyo", "ょ"),
            ("ra", "ら"),
            ("ri", "り"),
            ("ru", "る"),
            ("re", "れ"),
            ("ro", "ろ"),
            ("wa", "わ"),
            ("xwa", "ゎ"),
            ("lwa", "ゎ"),
            ("wyi", "ゐ"),
            ("wye", "ゑ"),
            ("wo", "を"),
            ("nn", "ん"),
            ("ye", "いぇ"),
            ("va", "ゔぁ"),
            ("vi", "ゔぃ"),
            ("ve", "ゔぇ"),
            ("vo", "ゔぉ"),
            ("kya", "きゃ"),
            ("kyu", "きゅ"),
            ("kye", "きぇ"),
            ("kyo", "きょ"),
            ("gya", "ぎゃ"),
            ("gyu", "ぎゅ"),
            ("gye", "ぎぇ"),
            ("gyo", "ぎょ"),
            ("qa", "くぁ"),
            ("kwa", "くぁ"),
            ("qwa", "くぁ"),
            ("qi", "くぃ"),
            ("kwi", "くぃ"),
            ("qwi", "くぃ"),
            ("qu", "くぅ"),
            ("kwu", "くぅ"),
            ("qwu", "くぅ"),
            ("qe", "くぇ"),
            ("kwe", "くぇ"),
            ("qwe", "くぇ"),
            ("qo", "くぉ"),
            ("kwo", "くぉ"),
            ("qwo", "くぉ"),
            ("gwa", "ぐぁ"),
            ("gwi", "ぐぃ"),
            ("gwu", "ぐぅ"),
            ("gwe", "ぐぇ"),
            ("gwo", "ぐぉ"),
            ("sha", "しゃ"),
            ("sya", "しゃ"),
            ("shu", "しゅ"),
            ("syu", "しゅ"),
            ("she", "しぇ"),
            ("sye", "しぇ"),
            ("sho", "しょ"),
            ("syo", "しょ"),
            ("ja", "じゃ"),
            ("zya", "じゃ"),
            ("jya", "じゃ"),
            ("jyi", "じぃ"),
            ("ju", "じゅ"),
            ("zyu", "じゅ"),
            ("jyu", "じゅ"),
            ("je", "じぇ"),
            ("zye", "じぇ"),
            ("jye", "じぇ"),
            ("jo", "じょ"),
            ("zyo", "じょ"),
            ("jyo", "じょ"),
            ("swa", "すぁ"),
            ("swi", "すぃ"),
            ("swu", "すぅ"),
            ("swe", "すぇ"),
            ("swo", "すぉ"),
            ("cha", "ちゃ"),
            ("cya", "ちゃ"),
            ("tya", "ちゃ"),
            ("tyi", "ちぃ"),
            ("cyi", "ちぃ"),
            ("chu", "ちゅ"),
            ("cyu", "ちゅ"),
            ("tyu", "ちゅ"),
            ("che", "ちぇ"),
            ("cye", "ちぇ"),
            ("tye", "ちぇ"),
            ("cho", "ちょ"),
            ("cyo", "ちょ"),
            ("tyo", "ちょ"),
            ("tsa", "つぁ"),
            ("tsi", "つぃ"),
            ("tse", "つぇ"),
            ("tso", "つぉ"),
            ("tha", "てゃ"),
            ("thi", "てぃ"),
            ("thu", "てゅ"),
            ("the", "てぇ"),
            ("tho", "てょ"),
            ("twa", "とぁ"),
            ("twi", "とぃ"),
            ("twu", "とぅ"),
            ("twe", "とぇ"),
            ("two", "とぉ"),
            ("dya", "ぢゃ"),
            ("dyi", "ぢぃ"),
            ("dyu", "ぢゅ"),
            ("dye", "ぢぇ"),
            ("dyo", "ぢょ"),
            ("dha", "でゃ"),
            ("dhi", "でぃ"),
            ("dhu", "でゅ"),
            ("dhe", "でぇ"),
            ("dho", "でょ"),
            ("dwa", "どぁ"),
            ("dwi", "どぃ"),
            ("dwu", "どぅ"),
            ("dwe", "どぇ"),
            ("dwo", "どぉ"),
            ("nya", "にゃ"),
            ("nyi", "にぃ"),
            ("nyu", "にゅ"),
            ("nye", "にぇ"),
            ("nyo", "にょ"),
            ("hya", "ひゃ"),
            ("hyi", "ひぃ"),
            ("hyu", "ひゅ"),
            ("hye", "ひぇ"),
            ("hyo", "ひょ"),
            ("bya", "びゃ"),
            ("byi", "びぃ"),
            ("byu", "びゅ"),
            ("bye", "びぇ"),
            ("byo", "びょ"),
            ("pya", "ぴゃ"),
            ("pyi", "ぴぃ"),
            ("pyu", "ぴゅ"),
            ("pye", "ぴぇ"),
            ("pyo", "ぴょ"),
            ("fa", "ふぁ"),
            ("hwa", "ふぁ"),
            ("fwa", "ふぁ"),
            ("fi", "ふぃ"),
            ("hwi", "ふぃ"),
            ("fwi", "ふぃ"),
            ("fwu", "ふぅ"),
            ("fe", "ふぇ"),
            ("hwe", "ふぇ"),
            ("fwe", "ふぇ"),
            ("fo", "ふぉ"),
            ("hwo", "ふぉ"),
            ("fwo", "ふぉ"),
            ("fya", "ふゃ"),
            ("fyu", "ふゅ"),
            ("fyo", "ふょ"),
            ("mya", "みゃ"),
            ("myi", "みぃ"),
            ("myu", "みゅ"),
            ("mye", "みぇ"),
            ("myo", "みょ"),
            ("rya", "りゃ"),
            ("ryi", "りぃ"),
            ("ryu", "りゅ"),
            ("rye", "りぇ"),
            ("ryo", "りょ"),
            ("wi", "うぃ"),
            ("we", "うぇ"),
            ("wha", "うぁ"),
            ("whi", "うぃ"),
            ("whu", "う"),
            ("whe", "うぇ"),
            ("who", "うぉ"),
            ("bb", "っb"),
            ("cc", "っc"),
            ("dd", "っd"),
            ("ff", "っf"),
            ("gg", "っg"),
            ("hh", "っh"),
            ("jj", "っj"),
            ("kk", "っk"),
            ("ll", "っl"),
            ("mm", "っm"),
            ("pp", "っp"),
            ("qq", "っq"),
            ("rr", "っr"),
            ("ss", "っs"),
            ("tt", "っt"),
            ("vv", "っv"),
            ("ww", "っw"),
            ("xx", "っx"),
            ("yy", "っy"),
            ("zz", "っz"),
            ("ny", "ny"),
            ("xn", "ん"),
            ("zh", "←"),
            ("zj", "↓"),
            ("zk", "↑"),
            ("zl", "→"),
        ];

        let mut rules: Vec<(Vec<KeyElement>, Vec<ValueElement>)> =
            Vec::with_capacity(PAIRS.len() + 3);
        for &(k, v) in PAIRS {
            let key = k
                .chars()
                .map(|ch| KeyElement::Piece(InputPiece::Char(ch)))
                .collect();
            let val = v.chars().map(ValueElement::Char).collect();
            rules.push((key, val));
        }

        // Special azooKey defaultRomanToKanaPieceMap rules
        rules.push((vec![KeyElement::Piece(InputPiece::Separator)], vec![]));
        rules.push((
            vec![
                KeyElement::Piece(InputPiece::Char('n')),
                KeyElement::Piece(InputPiece::Separator),
            ],
            vec![ValueElement::Char('ん')],
        ));
        rules.push((
            vec![KeyElement::Piece(InputPiece::Char('n')), KeyElement::Any1],
            vec![ValueElement::Char('ん'), ValueElement::Any1],
        ));

        InputTable::new(rules)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn golden_terminal_n_followed_by_direct_uppercase_preserves_n_and_direct_style() {
        // Case 1: single `n` + Shift+A + `wosaiyousuru` -> `あんAをさいようする`
        let mut buf = ComposingBuffer::new();
        buf.insert_at_cursor("an", InputStyle::Roman2Kana);
        assert_eq!(buf.convert_target(), "あn");
        buf.insert_at_cursor("A", InputStyle::Direct);
        assert_eq!(buf.convert_target(), "あんA");
        buf.insert_at_cursor("wosaiyousuru", InputStyle::Roman2Kana);
        assert_eq!(buf.convert_target(), "あんAをさいようする");
        assert!(buf
            .elements()
            .contains(&InputElement::separator(InputStyle::Roman2Kana)));

        // Case 2: double `nn` + Shift+A + `wosaiyousuru` -> `あんAをさいようする`
        let mut buf2 = ComposingBuffer::new();
        buf2.insert_at_cursor("ann", InputStyle::Roman2Kana);
        assert_eq!(buf2.convert_target(), "あん");
        buf2.insert_at_cursor("A", InputStyle::Direct);
        buf2.insert_at_cursor("wosaiyousuru", InputStyle::Roman2Kana);
        assert_eq!(buf2.convert_target(), "あんAをさいようする");
    }

    #[test]
    fn golden_consecutive_uppercase_direct_input_preserves_all_direct_chars() {
        let mut buf = ComposingBuffer::new();
        buf.insert_at_cursor("an", InputStyle::Roman2Kana);
        buf.insert_at_cursor("A", InputStyle::Direct);
        buf.insert_at_cursor("B", InputStyle::Direct);
        buf.insert_at_cursor("C", InputStyle::Direct);
        buf.insert_at_cursor("no", InputStyle::Roman2Kana);
        assert_eq!(buf.convert_target(), "あんABCの");
        assert_eq!(buf.cursor(), 6);
    }

    #[test]
    fn golden_mid_cursor_insert_delete_and_prefix_complete_preserve_styles() {
        let mut buf = ComposingBuffer::new();
        buf.insert_at_cursor("nihon", InputStyle::Roman2Kana);
        buf.insert_at_cursor("go", InputStyle::Roman2Kana);
        assert_eq!(buf.convert_target(), "にほんご");
        assert_eq!(buf.cursor(), 4);

        // Move cursor between ほ and ん (cursor = 2)
        assert_eq!(buf.move_cursor(-2), -2);
        assert_eq!(buf.cursor(), 2);
        assert_eq!(buf.convert_target_before_cursor(), "にほ");

        // Insert DIRECT 'X' in the middle
        buf.insert_at_cursor("X", InputStyle::Direct);
        assert_eq!(buf.convert_target(), "にほXんご");
        assert_eq!(buf.cursor(), 3);

        // Delete backward removes 'X'
        buf.delete_backward(1);
        assert_eq!(buf.convert_target(), "にほんご");
        assert_eq!(buf.cursor(), 2);

        // Delete forward removes 'ん'
        buf.delete_forward(1);
        assert_eq!(buf.convert_target(), "にほご");
        assert_eq!(buf.cursor(), 2);

        // Prefix complete 2 chars (`にほ`), remaining `ご` -> cursor jumps to end (1)
        buf.prefix_complete(2);
        assert_eq!(buf.convert_target(), "ご");
        assert_eq!(buf.cursor(), 1);
    }

    #[test]
    fn golden_typo_correction_then_append_direct_and_kana_then_differential_revert() {
        let mut buf = ComposingBuffer::new();
        buf.insert_at_cursor("uresui", InputStyle::Roman2Kana);
        assert_eq!(buf.convert_target(), "うれすい");

        let snap = buf.apply_correction("うれしい", None, false);
        assert_eq!(buf.convert_target(), "うれしい");
        assert!(buf.has_intact_applied_prefix(&snap));

        // User continues typing DIRECT uppercase + ROMAN2KANA
        buf.insert_at_cursor("A", InputStyle::Direct);
        buf.insert_at_cursor("koto", InputStyle::Roman2Kana);
        assert_eq!(buf.convert_target(), "うれしいAこと");
        assert!(buf.has_intact_applied_prefix(&snap));

        // Revert restores original reading + preserves DIRECT 'A' and 'こと'
        assert!(buf.revert_correction(&snap, true));
        assert_eq!(buf.convert_target(), "うれすいAこと");
        assert!(buf
            .elements()
            .contains(&InputElement::character('A', InputStyle::Direct)));
    }

    #[test]
    fn golden_chained_second_auto_correction_reverts_to_first_original() {
        let mut buf = ComposingBuffer::new();
        buf.insert_at_cursor("konniti", InputStyle::Roman2Kana);
        assert_eq!(buf.convert_target(), "こんいち");

        // 1st auto-correction
        let snap1 = buf.apply_correction("こんにち", None, false);
        assert_eq!(buf.convert_target(), "こんにち");

        // User keeps typing
        buf.insert_at_cursor("ha", InputStyle::Roman2Kana);
        assert_eq!(buf.convert_target(), "こんにちは");

        // 2nd chained auto-correction (refinement)
        let snap2 = buf.apply_correction("こんばんは", Some(&snap1), true);
        assert!(snap2.refined);
        assert_eq!(buf.convert_target(), "こんばんは");

        // Revert from 2nd correction must restore 1st original + trailing `ha`
        assert!(buf.revert_correction(&snap2, false));
        assert_eq!(buf.convert_target(), "こんいちは");
    }

    #[test]
    fn golden_differential_revert_inserts_frozen_separator_between_roman_runs() {
        let mut buf = ComposingBuffer::new();
        buf.insert_at_cursor("an", InputStyle::Roman2Kana);
        assert_eq!(buf.convert_target(), "あn");

        let snap = buf.apply_correction("あん", None, false);
        buf.insert_at_cursor("a", InputStyle::Roman2Kana);
        assert_eq!(buf.convert_target(), "あんあ");

        // Without a FROZEN separator, `an` + `a` would merge into `あな`!
        assert!(buf.revert_correction(&snap, true));
        assert_eq!(buf.convert_target(), "あnあ");
    }

    #[test]
    fn golden_repeated_backspace_and_surrogate_pair_utf16_offsets() {
        let mut buf = ComposingBuffer::new();
        buf.insert_at_cursor("kya", InputStyle::Roman2Kana);
        buf.insert_at_cursor("\u{20BB7}", InputStyle::Direct);
        assert_eq!(buf.convert_target(), "きゃ\u{20BB7}");
        assert_eq!(buf.convert_target_len(), 3);
        assert_eq!(buf.convert_target_utf16_len(), 4);
        assert_eq!(buf.cursor(), 3);
        assert_eq!(buf.cursor_utf16(), 4);

        // Mid-surrogate UTF-16 offset (3) is not an independent boundary
        assert!(!buf.is_independent_input_boundary_utf16(3));
        assert!(buf.is_independent_input_boundary_utf16(2));
        assert!(buf.is_independent_input_boundary_utf16(4));

        // Repeated backspace deletes surrogate kanji (1 scalar), then ゃ, then き, then no-op on empty
        buf.delete_backward(1);
        assert_eq!(buf.convert_target(), "きゃ");
        buf.delete_backward(1);
        assert_eq!(buf.convert_target(), "き");
        buf.delete_backward(1);
        assert_eq!(buf.convert_target(), "");
        buf.delete_backward(1);
        assert!(buf.is_empty());
    }

    #[test]
    fn golden_raw_romaji_restores_nn_across_separator_before_vowel() {
        let mut buf = ComposingBuffer::from_elements(
            vec![
                InputElement::character('a', InputStyle::Roman2Kana),
                InputElement::character('n', InputStyle::Roman2Kana),
                InputElement::separator(InputStyle::Roman2Kana),
                InputElement::character('a', InputStyle::Roman2Kana),
            ],
            None,
        );
        assert_eq!(buf.convert_target(), "あんあ");
        assert_eq!(buf.raw_romaji_if_pure_at_end().as_deref(), Some("anna"));
        buf.insert_at_cursor("X", InputStyle::Direct);
        assert_eq!(buf.raw_romaji_if_pure_at_end(), None);
    }

    #[test]
    fn golden_backspace_into_applied_prefix_invalidates_correction_snapshot() {
        let mut buf = ComposingBuffer::new();
        buf.insert_at_cursor("uresui", InputStyle::Roman2Kana);
        let snap = buf.apply_correction("うれしい", None, false);
        buf.delete_backward(1);
        assert_eq!(buf.convert_target(), "うれし");
        assert!(!buf.has_intact_applied_prefix(&snap));
        assert_eq!(buf.build_differential_revert(&snap), None);
    }
}
