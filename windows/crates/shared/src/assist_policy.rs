//! Assistance decisions shared by TSF and InputConnection hosts.
//! Hosts retain editor snapshots and execute a plan before installing its new state.
use serde::{Deserialize, Serialize};

pub const TYPO_CORRECTION: u64 = 999901;
pub const PREDICTIVE: u64 = 999902;
pub const TRANSLATION: u64 = 999904;
pub const FIRST_PRESENTATION_WAIT_MS: u64 = 200;

/// Strength preset controlling automatic typo-correction thresholds (Plan C / B / A).
#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum AutoTypoCorrectionStrength {
    Off,
    Conservative,
    #[default]
    Standard,
    Aggressive,
}

impl AutoTypoCorrectionStrength {
    pub fn is_enabled(self) -> bool {
        self != Self::Off
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::Conservative => "conservative",
            Self::Standard => "standard",
            Self::Aggressive => "aggressive",
        }
    }

    pub fn from_str_lossy(value: &str) -> Self {
        match value.trim().to_ascii_lowercase().replace('-', "_").as_str() {
            "off" | "disabled" | "none" | "false" => Self::Off,
            "conservative" | "low" | "cautious" | "plan_c" => Self::Conservative,
            "aggressive" | "high" | "strong" | "plan_a" => Self::Aggressive,
            _ => Self::Standard,
        }
    }

    pub const fn to_u8(self) -> u8 {
        match self {
            Self::Off => 0,
            Self::Conservative => 1,
            Self::Standard => 2,
            Self::Aggressive => 3,
        }
    }

    pub const fn from_u8(value: u8) -> Self {
        match value {
            0 => Self::Off,
            1 => Self::Conservative,
            3 => Self::Aggressive,
            _ => Self::Standard,
        }
    }
}

#[derive(Clone, Copy, Debug, Serialize, PartialEq, Eq)]
pub struct AssistRequestPlan {
    pub correction: bool,
    pub prediction: bool,
}

/// Normal conversion is the first correction stage. Run the model fallback
/// only for an uncorrected snapshot, and suppress sentence prediction while
/// an applied correction (or its undo state) is active.
pub fn request_plan(
    correction_enabled: bool,
    prediction_enabled: bool,
    applied: bool,
    observed: &str,
    corrected: &str,
) -> AssistRequestPlan {
    request_plan_for_state(
        correction_enabled,
        prediction_enabled,
        applied,
        applied,
        observed,
        corrected,
    )
}

pub fn request_plan_for_state(
    correction_enabled: bool,
    prediction_enabled: bool,
    applied: bool,
    revert_available: bool,
    observed: &str,
    corrected: &str,
) -> AssistRequestPlan {
    AssistRequestPlan {
        correction: correction_enabled
            && !applied
            && assist_reading(observed, corrected, true).is_some(),
        prediction: prediction_enabled && !applied && !revert_available,
    }
}

/// A corrected normal candidate owns the reading used for prediction. Another
/// correction pass must not replace it using the old observed reading.
pub fn assist_reading<'a>(
    observed: &'a str,
    corrected: &'a str,
    correction: bool,
) -> Option<&'a str> {
    if corrected.is_empty() || corrected == observed {
        Some(observed)
    } else if correction {
        None
    } else {
        Some(corrected)
    }
}

pub fn first_result_ready(
    prediction_done: bool,
    correction_done: bool,
    automatic: bool,
    elapsed_ms: u64,
) -> bool {
    automatic || (prediction_done && (correction_done || elapsed_ms >= FIRST_PRESENTATION_WAIT_MS))
}

fn assist_rank(id: u64) -> u8 {
    match id {
        TRANSLATION => 3,
        TYPO_CORRECTION => 2,
        PREDICTIVE => 1,
        _ => 0,
    }
}

/// Force correction (and translation) priority over predictive continuations
/// even when prediction scored higher or arrived first, while keeping
/// equal/lower-rank late arrivals from displacing the current target.
pub fn choose_primary(choices: &[(u32, u64)], displayed: Option<u64>) -> Option<u64> {
    let best = choices
        .iter()
        .max_by_key(|(score, id)| (assist_rank(*id), *score))
        .map(|(_, id)| *id);
    match (displayed, best) {
        (Some(current), Some(candidate)) if assist_rank(candidate) > assist_rank(current) => {
            Some(candidate)
        }
        _ => displayed.or(best),
    }
}

pub fn priority_index(ids: &[u64], displayed: Option<u64>) -> Option<(usize, u64)> {
    displayed
        .into_iter()
        .chain([TRANSLATION, TYPO_CORRECTION, PREDICTIVE])
        .find_map(|id| {
            ids.iter()
                .position(|candidate| *candidate == id)
                .map(|i| (i, id))
        })
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum AdoptionAction {
    Ignore,
    ReplaceComposition,
    CommitText,
}

/// Platform safety (editor identity, request generation, privacy) is checked
/// before calling this policy. Only corrections can be applied automatically.
pub fn adoption_action(id: u64, explicit: bool, automatic: bool, applied: bool) -> AdoptionAction {
    match id {
        TYPO_CORRECTION if !applied && (explicit || automatic) => {
            AdoptionAction::ReplaceComposition
        }
        PREDICTIVE | TRANSLATION if explicit => AdoptionAction::CommitText,
        _ => AdoptionAction::Ignore,
    }
}

/// True when a typo correction repaired only the hiragana reading so normal
/// conversion should convert it instead of locking the surface literal.
pub fn is_reading_only_correction(surface: &str) -> bool {
    !surface.is_empty()
        && surface.chars().all(|c| {
            ('\u{3041}'..='\u{3096}').contains(&c)
                || matches!(
                    c,
                    '\u{309D}'
                        | '\u{309E}'
                        | '\u{30FC}'
                        | '、'
                        | '。'
                        | '！'
                        | '？'
                        | '!'
                        | '?'
                        | '・'
                )
        })
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AppliedCorrectionDisplay {
    pub source: String,
    pub replacement: String,
}

/// Shared display pair for an applied typo correction across Windows and Android.
/// Reading-only corrections compare original reading -> repaired reading;
/// surface-level replacements compare pre-correction surface -> applied surface.
pub fn applied_correction_display(
    source_reading: &str,
    baseline_surface: &str,
    converter_input: &str,
    applied_surface: &str,
) -> AppliedCorrectionDisplay {
    if is_reading_only_correction(converter_input) {
        let source = if !source_reading.is_empty() {
            source_reading
        } else {
            baseline_surface
        };
        let replacement = if !converter_input.is_empty() {
            converter_input
        } else {
            applied_surface
        };
        AppliedCorrectionDisplay {
            source: source.to_owned(),
            replacement: replacement.to_owned(),
        }
    } else {
        let source = if !baseline_surface.is_empty() {
            baseline_surface
        } else {
            source_reading
        };
        let replacement = if !applied_surface.is_empty() {
            applied_surface
        } else {
            converter_input
        };
        AppliedCorrectionDisplay {
            source: source.to_owned(),
            replacement: replacement.to_owned(),
        }
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct Acceptance {
    pub reading: String,
    pub surface: String,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct UndoneCorrection {
    pub reading: String,
    pub surface: String,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default, rename_all = "camelCase")]
pub struct CorrectionState {
    accepted: Vec<Acceptance>,
    protected: Vec<String>,
    #[serde(default)]
    undone: Vec<UndoneCorrection>,
    pub rejected_reading: Option<String>,
    pub rejected_surface: Option<String>,
    pub hold_auto_commit: bool,
    undo: Option<CorrectionUndo>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
struct CorrectionUndo {
    #[serde(default)]
    reading: String,
    surface: String,
    accepted: Vec<Acceptance>,
    protected: Vec<String>,
    hold_auto_commit: bool,
    #[serde(default)]
    edited_after_apply: bool,
}

impl CorrectionState {
    pub fn is_applied(&self) -> bool {
        self.undo
            .as_ref()
            .is_some_and(|undo| !undo.edited_after_apply)
    }

    pub fn can_revert(&self) -> bool {
        self.undo.is_some()
    }

    fn can_install(
        &self,
        reading: &str,
        surface: &str,
        explicit: bool,
        pending_romaji: bool,
    ) -> bool {
        !reading.is_empty()
            && reading.chars().count() <= 512
            && !surface.trim().is_empty()
            && surface.chars().count() <= 512
            && !self.is_applied()
            && (explicit || !pending_romaji)
    }

    fn install_correction(
        &mut self,
        reading: &str,
        surface: &str,
        explicit: bool,
        undo_accepted: Vec<Acceptance>,
        undo_protected: Vec<String>,
        undo_hold_auto_commit: bool,
    ) {
        self.undo = Some(CorrectionUndo {
            reading: reading.into(),
            surface: surface.into(),
            accepted: undo_accepted,
            protected: undo_protected,
            hold_auto_commit: undo_hold_auto_commit,
            edited_after_apply: false,
        });
        if explicit {
            self.accepted.push(Acceptance {
                reading: reading.into(),
                surface: surface.into(),
            });
        }
        self.protected.push(surface.into());
        if self.accepted.len() > 8 {
            self.accepted.remove(0);
        }
        if self.protected.len() > 8 {
            self.protected.remove(0);
        }
        self.hold_auto_commit = true;
        self.rejected_reading = None;
        self.rejected_surface = None;
    }

    /// The caller installs this mutated copy only after the editor accepted
    /// the replacement. Failed editor transactions retain the previous state.
    pub fn apply(
        &mut self,
        reading: &str,
        surface: &str,
        explicit: bool,
        pending_romaji: bool,
    ) -> bool {
        if !self.can_install(reading, surface, explicit, pending_romaji) {
            return false;
        }
        let undo_accepted = self.accepted.clone();
        let undo_protected = self.protected.clone();
        let undo_hold = self.hold_auto_commit;
        self.install_correction(
            reading,
            surface,
            explicit,
            undo_accepted,
            undo_protected,
            undo_hold,
        );
        true
    }

    /// Replaces the currently active automatic correction with a context-refined
    /// one while retaining the pre-initial-apply baseline for undo/reversion.
    pub fn refine(
        &mut self,
        origin_reading: &str,
        surface: &str,
        explicit: bool,
        pending_romaji: bool,
    ) -> bool {
        if !self.can_install(origin_reading, surface, explicit, pending_romaji) {
            return false;
        }
        let Some(prev_undo) = self.undo.take() else {
            return self.apply(origin_reading, surface, explicit, pending_romaji);
        };
        self.accepted = prev_undo.accepted.clone();
        self.protected = prev_undo.protected.clone();
        self.install_correction(
            origin_reading,
            surface,
            explicit,
            prev_undo.accepted,
            prev_undo.protected,
            prev_undo.hold_auto_commit,
        );
        true
    }

    /// Silently reverts an automatic correction after growing context shows the
    /// unaltered input is valid, dropping undo and releasing auto-commit hold.
    pub fn auto_revert(&mut self, origin_reading: &str, reverted_surface: &str) -> bool {
        let Some(undo) = self.undo.take() else {
            return false;
        };
        self.accepted = undo.accepted;
        self.protected = undo.protected;
        self.hold_auto_commit = false;
        self.rejected_reading = (!origin_reading.is_empty()).then(|| origin_reading.into());
        self.rejected_surface = (!reverted_surface.is_empty()).then(|| reverted_surface.into());
        true
    }

    pub fn revert(&mut self) -> bool {
        let Some(undo) = self.undo.take() else {
            return false;
        };
        self.accepted = undo.accepted;
        self.protected = undo.protected;
        self.hold_auto_commit = undo.hold_auto_commit;
        let rejected_reading = (!undo.reading.is_empty()).then_some(undo.reading);
        let rejected_surface = undo.surface;
        if !rejected_surface.is_empty() {
            let entry = UndoneCorrection {
                reading: rejected_reading.clone().unwrap_or_default(),
                surface: rejected_surface.clone(),
            };
            if !self.undone.contains(&entry) {
                self.undone.push(entry);
                if self.undone.len() > 8 {
                    self.undone.remove(0);
                }
            }
        }
        self.rejected_reading = rejected_reading;
        self.rejected_surface = Some(rejected_surface);
        true
    }

    pub fn edited(&mut self) {
        if !self.is_applied() {
            self.hold_auto_commit = false;
        }
        if let Some(undo) = self.undo.as_mut() {
            undo.edited_after_apply = true;
        }
        self.rejected_reading = None;
        self.rejected_surface = None;
    }

    pub fn discard_undo(&mut self) {
        self.undo = None;
    }

    /// Confirms an active (e.g. automatically applied) typo correction without
    /// committing the composition: promotes it to accepted learning, drops undo,
    /// and releases auto-commit hold while keeping the composition uncommitted.
    pub fn confirm(&mut self) -> bool {
        let Some(undo) = self.undo.take() else {
            return false;
        };
        if !undo.reading.is_empty() && !undo.surface.is_empty() {
            let entry = Acceptance {
                reading: undo.reading,
                surface: undo.surface,
            };
            if !self.accepted.contains(&entry) {
                self.accepted.push(entry);
                if self.accepted.len() > 8 {
                    self.accepted.remove(0);
                }
            }
        }
        self.hold_auto_commit = false;
        self.rejected_reading = None;
        self.rejected_surface = None;
        true
    }

    fn trim_common_suffix<'a>(left: &'a str, right: &'a str) -> (&'a str, &'a str) {
        let mut left_end = left.len();
        let mut right_end = right.len();
        let mut left_chars = left.chars().rev();
        let mut right_chars = right.chars().rev();
        while let (Some(lc), Some(rc)) = (left_chars.next(), right_chars.next()) {
            if lc != rc {
                break;
            }
            let next_left = left_end - lc.len_utf8();
            let next_right = right_end - rc.len_utf8();
            if next_left == 0 || next_right == 0 {
                break;
            }
            left_end = next_left;
            right_end = next_right;
        }
        (&left[..left_end], &right[..right_end])
    }

    fn matches_rejection(
        orig_reading: Option<&str>,
        rejected_surface: &str,
        input: &str,
        candidate: &str,
    ) -> bool {
        if rejected_surface.is_empty() {
            return false;
        }
        if candidate == rejected_surface {
            return true;
        }
        if let Some(orig) = orig_reading {
            if !orig.is_empty() {
                let (core_orig, core_surface) = Self::trim_common_suffix(orig, rejected_surface);
                if let (Some(in_tail), Some(cand_tail)) = (
                    input.strip_prefix(core_orig),
                    candidate.strip_prefix(core_surface),
                ) {
                    if in_tail == cand_tail {
                        return true;
                    }
                }
            }
        }
        false
    }

    /// Suppresses exact matches, boomerang re-corrections, and same-position
    /// re-proposals of corrections explicitly undone earlier in the same composition.
    pub fn is_rejected(&self, input: &str, candidate: &str) -> bool {
        if let Some(rejected_surface) = self.rejected_surface.as_deref() {
            if Self::matches_rejection(
                self.rejected_reading.as_deref(),
                rejected_surface,
                input,
                candidate,
            ) {
                return true;
            }
        }
        self.undone.iter().any(|entry| {
            Self::matches_rejection(
                (!entry.reading.is_empty()).then_some(entry.reading.as_str()),
                &entry.surface,
                input,
                candidate,
            )
        })
    }

    pub fn acceptances_for_commit(&self, displayed: &str) -> Vec<Acceptance> {
        let mut accepted = Vec::new();
        for entry in &self.accepted {
            if displayed.contains(&entry.surface) && !accepted.contains(entry) {
                accepted.push(entry.clone());
            }
        }
        accepted
    }

    pub fn fixed_prefix<'a>(&'a self, input: &str) -> &'a str {
        self.protected
            .iter()
            .filter(|surface| input.starts_with(surface.as_str()))
            .max_by_key(|surface| surface.len())
            .map(String::as_str)
            .unwrap_or_default()
    }

    pub fn committed(&mut self, displayed: &str) -> Vec<Acceptance> {
        let result = self.acceptances_for_commit(displayed);
        self.accepted.retain(|entry| !result.contains(entry));
        self.protected
            .retain(|surface| !displayed.contains(surface));
        self.undo = None;
        self.undone.clear();
        self.rejected_reading = None;
        self.rejected_surface = None;
        self.hold_auto_commit = false;
        result
    }
}

/// Pure, bounded JNI contract. No model, file access, process-global session or
/// conversion lock is involved. Session state belongs to one editor snapshot.
pub fn dispatch(value: &str) -> Result<serde_json::Value, String> {
    use serde_json::{json, Value};
    if value.len() > 131_072 {
        return Err("assist policy request exceeds limits".into());
    }
    let request: Value = serde_json::from_str(value).map_err(|error| error.to_string())?;
    let operation = request["op"].as_str().ok_or("missing policy operation")?;
    if operation == "ids" {
        return Ok(json!({
            "typoCorrection": TYPO_CORRECTION,
            "predictive": PREDICTIVE,
            "translation": TRANSLATION,
        }));
    }
    if operation == "plan" {
        let applied = request["applied"].as_bool().unwrap_or(false);
        let revert_available = request["revertAvailable"].as_bool().unwrap_or(applied);
        return Ok(json!(request_plan_for_state(
            request["correctionEnabled"].as_bool().unwrap_or(false),
            request["predictionEnabled"].as_bool().unwrap_or(false),
            applied,
            revert_available,
            request["reading"].as_str().unwrap_or_default(),
            request["baselineReading"].as_str().unwrap_or_default(),
        )));
    }
    if operation == "choose" {
        let choices: Vec<(u32, u64)> = serde_json::from_value(request["choices"].clone())
            .map_err(|error| error.to_string())?;
        if choices.len() > 8 {
            return Err("too many assist choices".into());
        }
        return Ok(json!({"selected": choose_primary(&choices, request["displayed"].as_u64())}));
    }
    if operation == "ready" {
        return Ok(
            json!({"waitMs": FIRST_PRESENTATION_WAIT_MS, "ready": first_result_ready(
                request["predictionDone"].as_bool().unwrap_or(false),
                request["correctionDone"].as_bool().unwrap_or(false),
                request["automatic"].as_bool().unwrap_or(false),
                request["elapsedMs"].as_u64().unwrap_or(0),
            )}),
        );
    }
    if operation == "adopt" {
        return Ok(json!({"action": adoption_action(
            request["id"].as_u64().unwrap_or(0),
            request["explicit"].as_bool().unwrap_or(false),
            request["automatic"].as_bool().unwrap_or(false),
            request["applied"].as_bool().unwrap_or(false),
        )}));
    }
    if operation == "isReadingOnly" {
        let surface = request["surface"].as_str().unwrap_or_default();
        if surface.chars().count() > 4096 {
            return Err("assist policy text exceeds limits".into());
        }
        return Ok(json!({"readingOnly": is_reading_only_correction(surface)}));
    }
    if operation == "appliedDisplay" {
        let source_reading = request["sourceReading"].as_str().unwrap_or_default();
        let baseline_surface = request["baselineSurface"].as_str().unwrap_or_default();
        let converter_input = request["converterInput"].as_str().unwrap_or_default();
        let applied_surface = request["appliedSurface"].as_str().unwrap_or_default();
        if source_reading.chars().count() > 4096
            || baseline_surface.chars().count() > 4096
            || converter_input.chars().count() > 4096
            || applied_surface.chars().count() > 4096
        {
            return Err("assist policy text exceeds limits".into());
        }
        return Ok(json!(applied_correction_display(
            source_reading,
            baseline_surface,
            converter_input,
            applied_surface,
        )));
    }
    let mut state: CorrectionState =
        serde_json::from_value(request.get("state").cloned().unwrap_or(json!({})))
            .map_err(|error| error.to_string())?;
    let reading = request["reading"].as_str().unwrap_or_default();
    let surface = request["surface"].as_str().unwrap_or_default();
    if reading.chars().count() > 4096 || surface.chars().count() > 4096 {
        return Err("assist policy text exceeds limits".into());
    }
    let result = match operation {
        "apply" => json!(state.apply(
            reading,
            surface,
            request["explicit"].as_bool().unwrap_or(false),
            request["pendingRomaji"].as_bool().unwrap_or(false)
        )),
        "refine" => json!(state.refine(
            reading,
            surface,
            request["explicit"].as_bool().unwrap_or(false),
            request["pendingRomaji"].as_bool().unwrap_or(false)
        )),
        "revert" => json!(state.revert()),
        "autoRevert" => json!(state.auto_revert(reading, surface)),
        "edited" => {
            state.edited();
            Value::Null
        }
        "discardUndo" => {
            state.discard_undo();
            Value::Null
        }
        "confirm" => json!(state.confirm()),
        "isRejected" => json!(state.is_rejected(reading, surface)),
        "acceptances" => json!(state.acceptances_for_commit(surface)),
        "committed" => json!(state.committed(surface)),
        "fixedPrefix" => json!(state.fixed_prefix(reading)),
        _ => return Err("unknown assist policy operation".into()),
    };
    Ok(json!({"state": state, "result": result}))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn correction_and_prediction_have_independent_settings() {
        for correction in [false, true] {
            for prediction in [false, true] {
                assert_eq!(
                    request_plan(correction, prediction, false, "しますた", ""),
                    AssistRequestPlan {
                        correction,
                        prediction
                    },
                );
                // Normal conversion suppresses another correction fallback while keeping prediction.
                assert_eq!(
                    request_plan(correction, prediction, false, "しますた", "しました"),
                    AssistRequestPlan {
                        correction: false,
                        prediction,
                    },
                );
                // An applied correction suppresses both another fallback and sentence prediction.
                assert_eq!(
                    request_plan(correction, prediction, true, "しますた", ""),
                    AssistRequestPlan {
                        correction: false,
                        prediction: false,
                    },
                );
                // Continuing to type after auto-apply allows refinement correction while keeping prediction suppressed.
                assert_eq!(
                    request_plan_for_state(
                        correction,
                        prediction,
                        false,
                        true,
                        "これからもよろ",
                        ""
                    ),
                    AssistRequestPlan {
                        correction,
                        prediction: false,
                    },
                );
            }
        }
        assert!(request_plan(true, false, false, "しました", "しました").correction);
    }

    #[test]
    fn request_plan_jni_contract_runs_the_same_fallback_policy() {
        let response = dispatch(r#"{"op":"plan","correctionEnabled":true,"predictionEnabled":false,"reading":"しますた"}"#).unwrap();
        assert_eq!(
            response,
            serde_json::json!({"correction":true,"prediction":false})
        );
        let response = dispatch(r#"{"op":"plan","correctionEnabled":true,"predictionEnabled":true,"reading":"しますた","baselineReading":"しました"}"#).unwrap();
        assert_eq!(
            response,
            serde_json::json!({"correction":false,"prediction":true})
        );
        let response = dispatch(r#"{"op":"plan","correctionEnabled":true,"predictionEnabled":true,"applied":true,"reading":"しますた"}"#).unwrap();
        assert_eq!(
            response,
            serde_json::json!({"correction":false,"prediction":false})
        );
        let response = dispatch(r#"{"op":"plan","correctionEnabled":true,"predictionEnabled":true,"applied":false,"revertAvailable":true,"reading":"これからもよろ"}"#).unwrap();
        assert_eq!(
            response,
            serde_json::json!({"correction":true,"prediction":false})
        );
    }

    #[test]
    fn assist_ids_expose_the_single_candidate_identity_source() {
        assert_eq!(
            dispatch(r#"{"op":"ids"}"#).unwrap(),
            serde_json::json!({
                "typoCorrection": TYPO_CORRECTION,
                "predictive": PREDICTIVE,
                "translation": TRANSLATION,
            })
        );
    }

    #[test]
    fn correction_always_wins_priority_and_replaces_displayed_prediction() {
        assert_eq!(
            choose_primary(&[(60, PREDICTIVE), (80, TYPO_CORRECTION)], None),
            Some(TYPO_CORRECTION)
        );
        assert_eq!(
            choose_primary(&[(60, PREDICTIVE), (30, TYPO_CORRECTION)], None),
            Some(TYPO_CORRECTION)
        );
        assert_eq!(
            choose_primary(&[(60, PREDICTIVE), (30, TYPO_CORRECTION)], Some(PREDICTIVE)),
            Some(TYPO_CORRECTION)
        );
        assert_eq!(
            choose_primary(&[(60, PREDICTIVE)], Some(TYPO_CORRECTION)),
            Some(TYPO_CORRECTION)
        );
        assert_eq!(
            choose_primary(&[(60, PREDICTIVE), (60, TYPO_CORRECTION)], None),
            Some(TYPO_CORRECTION)
        );
        assert!(!first_result_ready(true, false, false, 199));
        assert!(first_result_ready(true, false, false, 200));
        assert!(first_result_ready(false, false, true, 0));
        assert_eq!(
            adoption_action(PREDICTIVE, false, true, false),
            AdoptionAction::Ignore
        );
        assert_eq!(
            adoption_action(TYPO_CORRECTION, true, false, true),
            AdoptionAction::Ignore
        );
    }

    #[test]
    fn apply_edit_apply_cancel_and_commit_preserve_only_explicit_acceptance() {
        let mut state = CorrectionState::default();
        assert!(state.apply("がこう", "学校", true, false));
        state.edited();
        assert!(state.hold_auto_commit);
        state.edited();
        assert!(!state.hold_auto_commit);
        assert!(state.apply("学校にいきます", "学校へ行きます", false, false));
        assert!(state.revert());
        assert_eq!(state.rejected_surface.as_deref(), Some("学校へ行きます"));
        assert_eq!(state.fixed_prefix("学校に行きます"), "学校");
        assert!(state.committed("別候補").is_empty());
        assert_eq!(
            state.committed("学校に行きます"),
            vec![Acceptance {
                reading: "がこう".into(),
                surface: "学校".into()
            }]
        );
        assert!(state.committed("学校に行きます").is_empty());
    }

    #[test]
    fn pending_romaji_and_failed_transactions_do_not_replace_input() {
        let original = CorrectionState::default();
        let mut planned = original.clone();
        assert!(!planned.apply("なn", "何", false, true));
        assert_eq!(planned, original);
        assert!(planned.apply("なn", "何", true, true));
        assert!(!original.is_applied());
        assert!(planned.revert());
        assert!(planned.acceptances_for_commit("何").is_empty());
    }

    #[test]
    fn corrected_normal_candidate_owns_prediction_without_a_second_correction() {
        assert_eq!(
            assist_reading("しますた", "しました", false),
            Some("しました")
        );
        assert_eq!(assist_reading("しますた", "しました", true), None);
        assert_eq!(assist_reading("しました", "", true), Some("しました"));
        assert_eq!(
            assist_reading("しました", "しました", false),
            Some("しました")
        );
    }

    #[test]
    fn strength_lossy_and_u8_roundtrip_and_persistent_diff_undo() {
        for (raw, expected) in [
            ("off", AutoTypoCorrectionStrength::Off),
            ("disabled", AutoTypoCorrectionStrength::Off),
            ("none", AutoTypoCorrectionStrength::Off),
            ("false", AutoTypoCorrectionStrength::Off),
            ("conservative", AutoTypoCorrectionStrength::Conservative),
            ("plan-c", AutoTypoCorrectionStrength::Conservative),
            ("low", AutoTypoCorrectionStrength::Conservative),
            ("standard", AutoTypoCorrectionStrength::Standard),
            ("aggressive", AutoTypoCorrectionStrength::Aggressive),
            ("plan_a", AutoTypoCorrectionStrength::Aggressive),
            ("strong", AutoTypoCorrectionStrength::Aggressive),
            ("unknown", AutoTypoCorrectionStrength::Standard),
        ] {
            assert_eq!(AutoTypoCorrectionStrength::from_str_lossy(raw), expected);
        }
        for preset in [
            AutoTypoCorrectionStrength::Off,
            AutoTypoCorrectionStrength::Conservative,
            AutoTypoCorrectionStrength::Standard,
            AutoTypoCorrectionStrength::Aggressive,
        ] {
            assert_eq!(AutoTypoCorrectionStrength::from_u8(preset.to_u8()), preset);
            assert_eq!(
                preset.is_enabled(),
                preset != AutoTypoCorrectionStrength::Off
            );
        }

        let mut state = CorrectionState::default();
        assert!(state.apply("きょおは", "きょうは", false, false));
        assert!(state.is_applied());
        assert!(state.can_revert());

        // First edit keeps can_revert and hold_auto_commit, drops is_applied.
        state.edited();
        assert!(!state.is_applied());
        assert!(state.can_revert());
        assert!(state.hold_auto_commit);

        // Second edit drops hold_auto_commit, still allows explicit differential revert.
        state.edited();
        assert!(!state.hold_auto_commit);
        assert!(state.can_revert());

        // Revert records both reading and surface to block boomerang re-corrections.
        assert!(state.revert());
        assert!(!state.can_revert());
        assert!(state.is_rejected("きょおは", "きょうは"));
        assert!(state.is_rejected("きょおはいいてんき", "きょうはいいてんき"));
        assert!(!state.is_rejected("きょおはいいてんき", "きょうは良いてんき"));

        // A second apply after edited replaces undo while keeping accepted/protected.
        assert!(state.apply("がこう", "学校", true, false));
        state.edited();
        assert!(state.apply("いぃ", "いい", true, false));
        assert_eq!(state.acceptances_for_commit("学校がいい").len(), 2);
        state.discard_undo();
        assert!(!state.can_revert());
        assert_eq!(state.acceptances_for_commit("学校がいい").len(), 2);
    }

    #[test]
    fn refine_preserves_pre_initial_baseline_and_auto_revert_clears_undo_and_blocks_boomerang() {
        let mut state = CorrectionState::default();
        assert!(state.apply("きょおは", "きょうは", false, false));
        state.edited();
        assert!(state.refine("きょおはし", "きょおはし？", false, false));
        assert!(state.is_applied());
        assert!(state.can_revert());
        assert_eq!(state.fixed_prefix("きょおはし？"), "きょおはし？");

        state.edited();
        assert!(!state.is_applied());
        // Second refinement replaces superseded protected prefix and preserves true origin acceptance on explicit.
        assert!(state.refine("しゅてんします", "しゅってんします", true, false));
        assert_eq!(state.fixed_prefix("しゅってんします"), "しゅってんします");
        assert!(state.acceptances_for_commit("今日出展します").is_empty());
        assert_eq!(
            state.acceptances_for_commit("しゅってんします"),
            vec![Acceptance {
                reading: "しゅてんします".into(),
                surface: "しゅってんします".into(),
            }]
        );
        // After revert, neither intermediate auto-applied acceptance nor protected entry leaks.
        assert!(state.revert());
        assert!(!state.can_revert());
        assert!(state.acceptances_for_commit("しゅってんします").is_empty());
        assert_eq!(state.fixed_prefix("きょうは"), "");

        // auto_revert clears can_revert and hold_auto_commit, blocks boomerang, and clears on next edit.
        assert!(state.apply("しゅてん", "しゅうてん", false, false));
        state.edited();
        assert!(state.auto_revert("しゅてんどうじ", "しゅうてんどうじ"));
        assert!(!state.can_revert());
        assert!(!state.hold_auto_commit);
        assert!(state.is_rejected("しゅてんどうじ", "しゅうてんどうじ"));
        state.edited();
        assert!(!state.is_rejected("しゅてんどうじ", "しゅうてんどうじ"));

        // Verify JNI dispatch exposes refine and autoRevert.
        let applied = dispatch(
            &serde_json::json!({
                "op": "apply",
                "state": {},
                "reading": "しゅてん",
                "surface": "しゅうてん",
                "explicit": false,
                "pendingRomaji": false,
            })
            .to_string(),
        )
        .unwrap();
        let edited =
            dispatch(&serde_json::json!({"op": "edited", "state": applied["state"]}).to_string())
                .unwrap();
        let refined = dispatch(
            &serde_json::json!({
                "op": "refine",
                "state": edited["state"],
                "reading": "しゅてんし",
                "surface": "しゅってんし",
                "explicit": false,
                "pendingRomaji": false,
            })
            .to_string(),
        )
        .unwrap();
        assert_eq!(refined["result"], true);
        let reverted = dispatch(
            &serde_json::json!({
                "op": "autoRevert",
                "state": refined["state"],
                "reading": "しゅてんどうじ",
                "surface": "しゅうてんどうじ",
            })
            .to_string(),
        )
        .unwrap();
        assert_eq!(reverted["result"], true);
        assert!(reverted["state"]["undo"].is_null());
    }

    #[test]
    fn explicit_undo_is_remembered_across_edits_in_same_composition_and_cleared_on_commit() {
        let mut state = CorrectionState::default();
        assert!(state.apply("きょおは", "きょうは", false, false));
        assert!(state.revert());

        // Subsequent typing in the same sentence must not re-apply the undone span.
        state.edited();
        assert!(state.is_rejected("きょおは", "きょうは"));
        assert!(state.is_rejected("きょおはい", "きょうはい"));
        assert!(state.is_rejected("きょおはいいてんき", "きょうはいいてんき"));
        // Editing the shared suffix after the undone span still blocks the same span.
        assert!(state.is_rejected("きょおも", "きょうも"));
        // A different correction later in the same sentence is still allowed.
        assert!(!state.is_rejected("きょおはあしだ", "きょおはあした"));
        assert!(!state.is_rejected("きょおはいいてんき", "きょうは良いてんき"));

        // Accepting or undoing a later correction preserves the earlier undone memory.
        assert!(state.apply("きょおはあしだ", "きょおはあした", false, false));
        state.edited();
        assert!(state.is_rejected("きょおはあしたのよてい", "きょうはあしたのよてい"));
        assert!(state.revert());
        state.edited();
        assert!(state.is_rejected("きょおはいいてんき", "きょうはいいてんき"));
        assert!(state.is_rejected("きょおはあしだのよてい", "きょおはあしたのよてい"));

        // Committing the sentence clears remembered undos for the next sentence.
        let _ = state.committed("きょおはあしだのよてい");
        assert!(!state.is_rejected("きょおは", "きょうは"));
        assert!(!state.is_rejected("きょおはあしだ", "きょおはあした"));

        // Verify JNI dispatch preserves undone memory across edited() until committed().
        let applied = dispatch(
            &serde_json::json!({
                "op": "apply",
                "state": {},
                "reading": "きょおは",
                "surface": "きょうは",
                "explicit": false,
                "pendingRomaji": false,
            })
            .to_string(),
        )
        .unwrap();
        let reverted =
            dispatch(&serde_json::json!({"op": "revert", "state": applied["state"]}).to_string())
                .unwrap();
        let edited =
            dispatch(&serde_json::json!({"op": "edited", "state": reverted["state"]}).to_string())
                .unwrap();
        let still_rejected = dispatch(
            &serde_json::json!({
                "op": "isRejected",
                "state": edited["state"],
                "reading": "きょおはいいてんき",
                "surface": "きょうはいいてんき",
            })
            .to_string(),
        )
        .unwrap();
        assert_eq!(still_rejected["result"], true);
        let committed = dispatch(
            &serde_json::json!({
                "op": "committed",
                "state": edited["state"],
                "surface": "きょおはいいてんき",
            })
            .to_string(),
        )
        .unwrap();
        let after_commit = dispatch(
            &serde_json::json!({
                "op": "isRejected",
                "state": committed["state"],
                "reading": "きょおは",
                "surface": "きょうは",
            })
            .to_string(),
        )
        .unwrap();
        assert_eq!(after_commit["result"], false);
    }

    #[test]
    fn reading_only_and_applied_display_policy_is_shared_and_consistent() {
        assert!(is_reading_only_correction("あなをさいよう"));
        assert!(is_reading_only_correction("おかえり！"));
        assert!(!is_reading_only_correction(""));
        assert!(!is_reading_only_correction("ANAを採用する"));
        assert!(!is_reading_only_correction("あんAをさいよ"));

        let reading_display =
            applied_correction_display("あんAをさいよ", "ANAを採用", "あなをさいよう", "穴を採用");
        assert_eq!(reading_display.source, "あんAをさいよ");
        assert_eq!(reading_display.replacement, "あなをさいよう");

        let surface_display = applied_correction_display(
            "あしたのかいぎのおkせり",
            "明日の会議のおkせり",
            "明日の会議のおかえり",
            "明日の会議のおかえり",
        );
        assert_eq!(surface_display.source, "明日の会議のおkせり");
        assert_eq!(surface_display.replacement, "明日の会議のおかえり");

        let ro = dispatch(r#"{"op":"isReadingOnly","surface":"あなをさいよう"}"#).unwrap();
        assert_eq!(ro["readingOnly"], true);
        let disp = dispatch(
            r#"{"op":"appliedDisplay","sourceReading":"あんAをさいよ","baselineSurface":"ANAを採用","converterInput":"あなをさいよう","appliedSurface":"穴を採用"}"#,
        )
        .unwrap();
        assert_eq!(disp["source"], "あんAをさいよ");
        assert_eq!(disp["replacement"], "あなをさいよう");
    }

    #[test]
    fn confirm_promotes_automatic_correction_to_accepted_and_drops_undo() {
        let applied = dispatch(
            &serde_json::json!({
                "op": "apply",
                "reading": "おkせり",
                "surface": "おかえり",
                "explicit": false,
                "pendingRomaji": false,
            })
            .to_string(),
        )
        .unwrap();
        assert_eq!(applied["result"], true);
        assert_eq!(applied["state"]["holdAutoCommit"], true);

        let confirmed = dispatch(
            &serde_json::json!({
                "op": "confirm",
                "state": applied["state"],
            })
            .to_string(),
        )
        .unwrap();
        assert_eq!(confirmed["result"], true);
        assert_eq!(confirmed["state"]["holdAutoCommit"], false);
        assert!(confirmed["state"]["undo"].is_null());

        // Confirming a second time has nothing left to confirm.
        let second = dispatch(
            &serde_json::json!({
                "op": "confirm",
                "state": confirmed["state"],
            })
            .to_string(),
        )
        .unwrap();
        assert_eq!(second["result"], false);

        // Protected prefix remains active until commit, and commit yields the accepted pair.
        let fixed = dispatch(
            &serde_json::json!({
                "op": "fixedPrefix",
                "state": confirmed["state"],
                "reading": "おかえりなさい",
            })
            .to_string(),
        )
        .unwrap();
        assert_eq!(fixed["result"], "おかえり");

        let committed = dispatch(
            &serde_json::json!({
                "op": "committed",
                "state": confirmed["state"],
                "surface": "おかえりなさい",
            })
            .to_string(),
        )
        .unwrap();
        assert_eq!(
            committed["result"],
            serde_json::json!([{"reading": "おkせり", "surface": "おかえり"}])
        );
    }
}
