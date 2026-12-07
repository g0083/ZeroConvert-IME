//! The Windows assistance implementation is compiled directly, never translated.
// The shared assistance sources address policy through the Windows crate name.
// Resolve that path to this crate so one policy file serves both targets.
extern crate self as shared;

#[path = "../../../windows/crates/ai-assist/src/lib.rs"]
pub mod ai_assist;

pub mod bridge;

#[path = "../../../windows/crates/shared/src/composing_buffer.rs"]
pub mod composing_buffer;

#[path = "../../../windows/crates/shared/src/conversion_policy.rs"]
pub mod conversion_policy;

#[path = "../../../windows/crates/shared/src/cpu_tuning_policy.rs"]
pub mod cpu_tuning;

#[path = "../../../windows/crates/shared/src/english_dictionary.rs"]
pub mod english_dictionary;

#[path = "../../../windows/crates/shared/src/english_learning.rs"]
pub mod english_learning;

#[path = "../../../windows/crates/shared/src/assist_policy.rs"]
pub mod assist_policy;

#[path = "../../../windows/crates/shared/src/session_policy.rs"]
pub mod session_policy;

#[path = "../../../windows/crates/shared/src/learning_policy.rs"]
pub mod learning_policy;

#[path = "../../../windows/crates/shared/src/runtime_assets.rs"]
pub mod runtime_assets;
