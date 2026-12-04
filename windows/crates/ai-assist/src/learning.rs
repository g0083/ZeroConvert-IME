// ai_assist/learning.rs
// 次世代アシスト Phase 4: 「もしかして」確定時の自己学習フィードバック
//
// ユーザーが「💡 もしかして」候補を採用した事実を即時記録し、次回同じ誤字を
// 入力したときに 0ms で優先提示する。学習データはサーバー本体に隣接する
// 設定ディレクトリ (`%APPDATA%\\Azookey`) に保存し、外部ネットワークには
// 一切送信しない。

use std::collections::HashMap;
use std::fs;
use std::path::PathBuf;
use std::sync::{Mutex, OnceLock};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

/// 学習データファイル名。
const LEARNING_FILENAME: &str = "ai-assist-learning.json";
/// 学習データファイルのバージョン。
const LEARNING_FILE_VERSION: u32 = 2;
/// 保持する学習エントリ数の上限。
const MAX_LEARNING_ENTRIES: usize = 500;
/// 保持する自動適用抑止エントリ数の上限。
const MAX_SUPPRESSED_AUTO_ENTRIES: usize = 500;
/// 自動適用を長期抑止するまでの明示的取り消し回数。
pub const AUTO_APPLY_SUPPRESS_UNDO_THRESHOLD: u32 = 2;

/// 学習済みの誤字 1 件。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LearnedTypo {
    /// 誤入力の読み。
    pub reading: String,
    /// 正しい表記。
    pub surface: String,
    /// 採用された回数。
    pub count: u32,
    /// 最終更新時刻 (epoch ミリ秒)。
    pub updated_at_ms: u64,
}

/// 明示的に取り消された自動補正の履歴 1 件。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SuppressedAutoTypo {
    /// 正規化された元の読みスパン。
    pub reading: String,
    /// 取り消された補正先表記スパン。
    pub surface: String,
    /// 明示的に取り消された回数。
    pub undo_count: u32,
    /// 最終更新時刻 (epoch ミリ秒)。
    pub updated_at_ms: u64,
}

/// 学習データのファイル形式。
#[derive(Debug, Clone, Serialize, Deserialize)]
struct LearningFile {
    version: u32,
    #[serde(default)]
    entries: Vec<LearnedTypo>,
    #[serde(default)]
    suppressed_auto: Vec<SuppressedAutoTypo>,
}

/// 自動適用抑止のキー用に共通末尾・文節境界接頭辞を取り除いたスパンへ正規化する。
///
/// 1 文字だけの過剰な一般化を避けるため、正規化後も読み・表記ともに 2 文字以上を要求する。
pub fn normalize_suppression_span(reading: &str, surface: &str) -> Option<(String, String)> {
    let reading = reading.trim();
    let surface = surface.trim();
    if reading.is_empty() || surface.is_empty() || reading == surface {
        return None;
    }

    // 1. 共通末尾を削る（両側とも最低 2 文字残す）
    let mut r_end = reading.len();
    let mut s_end = surface.len();
    let mut r_count = reading.chars().count();
    let mut s_count = surface.chars().count();
    let mut r_rev = reading.chars().rev();
    let mut s_rev = surface.chars().rev();
    while let (Some(rc), Some(sc)) = (r_rev.next(), s_rev.next()) {
        if rc != sc || r_count <= 2 || s_count <= 2 {
            break;
        }
        r_end -= rc.len_utf8();
        s_end -= sc.len_utf8();
        r_count -= 1;
        s_count -= 1;
    }
    let r_trimmed = &reading[..r_end];
    let s_trimmed = &surface[..s_end];

    // 2. 共通接頭辞のうち最後の助詞・区切り文字境界までを削る（両側とも最低 2 文字残す）
    let mut prefix_bytes = 0usize;
    let mut last_boundary_bytes = 0usize;
    let mut last_boundary_chars = 0usize;
    let mut cur_chars = 0usize;
    for (rc, sc) in r_trimmed.chars().zip(s_trimmed.chars()) {
        if rc != sc {
            break;
        }
        prefix_bytes += rc.len_utf8();
        cur_chars += 1;
        if matches!(
            rc,
            'は' | 'が'
                | 'を'
                | 'に'
                | 'で'
                | 'と'
                | 'の'
                | 'へ'
                | 'も'
                | '、'
                | '。'
                | '　'
                | ' '
        ) {
            if r_count - cur_chars >= 2 && s_count - cur_chars >= 2 {
                last_boundary_bytes = prefix_bytes;
                last_boundary_chars = cur_chars;
            }
        }
    }
    let _ = last_boundary_chars;
    let final_r = &r_trimmed[last_boundary_bytes..];
    let final_s = &s_trimmed[last_boundary_bytes..];
    if final_r.is_empty() || final_s.is_empty() || final_r == final_s {
        return None;
    }
    Some((final_r.to_string(), final_s.to_string()))
}

/// 学習ストア。
#[derive(Debug, Default)]
pub struct TypoLearningStore {
    entries: HashMap<String, LearnedTypo>,
    suppressed_auto: HashMap<(String, String), SuppressedAutoTypo>,
    path: Option<PathBuf>,
    loaded: bool,
}

impl TypoLearningStore {
    /// 学習ストアを生成する。
    pub fn new(path: Option<PathBuf>) -> Self {
        Self {
            entries: HashMap::new(),
            suppressed_auto: HashMap::new(),
            path,
            loaded: false,
        }
    }

    /// 学習データをファイルから読み込む (未読み込みの場合のみ)。
    pub fn load(&mut self) {
        if self.loaded {
            return;
        }
        self.loaded = true;
        let Some(path) = self.path.clone() else {
            return;
        };
        let Ok(content) = fs::read_to_string(&path) else {
            return;
        };
        let Ok(parsed) = serde_json::from_str::<LearningFile>(&content) else {
            return;
        };
        for entry in parsed.entries {
            if entry.reading.is_empty() || entry.surface.is_empty() {
                continue;
            }
            self.entries.insert(entry.reading.clone(), entry);
        }
        for entry in parsed.suppressed_auto {
            if entry.reading.is_empty() || entry.surface.is_empty() || entry.undo_count == 0 {
                continue;
            }
            self.suppressed_auto
                .insert((entry.reading.clone(), entry.surface.clone()), entry);
        }
    }

    /// 読みに対応する学習済み表記を返す。
    pub fn lookup(&self, reading: &str) -> Option<&LearnedTypo> {
        self.entries.get(reading)
    }

    /// 誤字と正解の組を記録する。
    pub fn record(&mut self, reading: &str, surface: &str) {
        if reading.is_empty() || surface.is_empty() {
            return;
        }
        let count = self
            .entries
            .get(reading)
            .filter(|entry| entry.surface == surface)
            .map(|entry| entry.count.saturating_add(1))
            .unwrap_or(1);
        self.entries.insert(
            reading.to_string(),
            LearnedTypo {
                reading: reading.to_string(),
                surface: surface.to_string(),
                count,
                updated_at_ms: now_millis(),
            },
        );
        // 手動で明示採用されたら自動適用抑止をリセットして再昇格できるようにする。
        if let Some(key) = normalize_suppression_span(reading, surface) {
            self.suppressed_auto.remove(&key);
        }
        self.trim();
    }

    /// 自動補正の明示的取り消しを記録し、更新後の取り消し回数を返す。
    pub fn record_undo(&mut self, reading: &str, surface: &str) -> u32 {
        let Some((norm_reading, norm_surface)) = normalize_suppression_span(reading, surface)
        else {
            return 0;
        };
        let key = (norm_reading.clone(), norm_surface.clone());
        let undo_count = self
            .suppressed_auto
            .get(&key)
            .map(|entry| entry.undo_count.saturating_add(1))
            .unwrap_or(1);
        self.suppressed_auto.insert(
            key,
            SuppressedAutoTypo {
                reading: norm_reading,
                surface: norm_surface,
                undo_count,
                updated_at_ms: now_millis(),
            },
        );
        self.trim_suppressed_auto();
        undo_count
    }

    /// 指定の補正が明示的取り消しの蓄積により自動適用抑止対象かを返す。
    ///
    /// 候補リストへの提示自体は抑止しない（手動採用による再昇格経路を残すため）。
    pub fn is_auto_apply_suppressed(&self, input: &str, candidate: &str) -> bool {
        let Some(key) = normalize_suppression_span(input, candidate) else {
            return false;
        };
        self.suppressed_auto
            .get(&key)
            .is_some_and(|entry| entry.undo_count >= AUTO_APPLY_SUPPRESS_UNDO_THRESHOLD)
    }

    fn trim_suppressed_auto(&mut self) {
        if self.suppressed_auto.len() <= MAX_SUPPRESSED_AUTO_ENTRIES {
            return;
        }
        let mut entries: Vec<SuppressedAutoTypo> = self.suppressed_auto.values().cloned().collect();
        entries.sort_by(|left, right| right.updated_at_ms.cmp(&left.updated_at_ms));
        entries.truncate(MAX_SUPPRESSED_AUTO_ENTRIES);
        self.suppressed_auto = entries
            .into_iter()
            .map(|entry| ((entry.reading.clone(), entry.surface.clone()), entry))
            .collect();
    }

    /// 古いエントリを削除して上限を保つ。
    fn trim(&mut self) {
        if self.entries.len() <= MAX_LEARNING_ENTRIES {
            return;
        }
        let mut entries: Vec<LearnedTypo> = self.entries.values().cloned().collect();
        entries.sort_by(|left, right| right.updated_at_ms.cmp(&left.updated_at_ms));
        entries.truncate(MAX_LEARNING_ENTRIES);
        self.entries = entries
            .into_iter()
            .map(|entry| (entry.reading.clone(), entry))
            .collect();
    }

    /// 学習データをファイルへ保存する。
    pub fn save(&self) -> Result<(), String> {
        let Some(path) = self.path.as_ref() else {
            return Ok(());
        };
        let mut entries: Vec<LearnedTypo> = self.entries.values().cloned().collect();
        entries.sort_by(|left, right| right.updated_at_ms.cmp(&left.updated_at_ms));
        let mut suppressed_auto: Vec<SuppressedAutoTypo> =
            self.suppressed_auto.values().cloned().collect();
        suppressed_auto.sort_by(|left, right| right.updated_at_ms.cmp(&left.updated_at_ms));
        let file = LearningFile {
            version: LEARNING_FILE_VERSION,
            entries,
            suppressed_auto,
        };
        let serialized = serde_json::to_string_pretty(&file).map_err(|error| error.to_string())?;

        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).map_err(|error| error.to_string())?;
        }
        let temporary = path.with_extension("json.tmp");
        fs::write(&temporary, serialized.as_bytes()).map_err(|error| error.to_string())?;
        fs::rename(&temporary, path).map_err(|error| error.to_string())
    }

    /// 学習エントリ数。
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// 学習エントリが空かどうか。
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// 1 件の学習を削除し、ファイルへ保存する。
    ///
    /// 読みだけでなく表記も照合する。同じ誤字読みから複数の表記を学んだ場合に、
    /// 選ばなかった表記の履歴まで巻き添えで消さないため。
    pub fn remove(&mut self, reading: &str, surface: &str) -> bool {
        let removed = match self.entries.get(reading) {
            Some(entry) if entry.surface == surface => self.entries.remove(reading).is_some(),
            _ => false,
        };
        if removed {
            let _ = self.save();
        }
        removed
    }

    /// 学習をすべて削除し、ファイルへ保存する。
    pub fn remove_all(&mut self) -> bool {
        if self.entries.is_empty() && self.suppressed_auto.is_empty() {
            return false;
        }
        self.entries.clear();
        self.suppressed_auto.clear();
        match self.save() {
            Ok(()) => true,
            Err(_) => false,
        }
    }
}

/// グローバルな学習ストア。
static LEARNING_STORE: OnceLock<Mutex<TypoLearningStore>> = OnceLock::new();

/// 現在の epoch ミリ秒。
fn now_millis() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_millis() as u64)
        .unwrap_or_default()
}

/// 学習ストアの既定パス。
pub fn learning_store_path() -> Option<PathBuf> {
    super::runtime::settings_path()
        .and_then(|settings| settings.parent().map(|root| root.join(LEARNING_FILENAME)))
}

/// グローバルな学習ストアを返す。
fn store() -> &'static Mutex<TypoLearningStore> {
    LEARNING_STORE.get_or_init(|| Mutex::new(TypoLearningStore::new(learning_store_path())))
}

/// 学習データを非同期で読み込む。
///
/// 起動時の読み込みは打鍵レイテンシに影響させないため、呼び出し側で
/// バックグラウンドスレッドから実行する。
pub fn load_learning_store() -> usize {
    let mut guard = match store().lock() {
        Ok(guard) => guard,
        Err(poisoned) => poisoned.into_inner(),
    };
    guard.load();
    guard.len()
}

/// 学習済みデータとの一致結果。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LearnedMatch {
    /// 一致した読みの断片 (読み全体と一致した場合は読み全体)。
    pub reading: String,
    /// 正しい表記。
    pub surface: String,
    /// 採用された回数。
    pub count: u32,
}

/// 読みに対して学習済みの表記を返す。
///
/// 1. 読み全体の一致を優先し、2. 読み末尾の語句一致を次に試す。
///
/// 語句一致は 3 文字以上を要求し、短い断片の偶然の一致で誤補正しない。
pub fn lookup_learned_typo(reading: &str) -> Option<LearnedMatch> {
    if !super::runtime::read_learning() {
        return None;
    }
    let trimmed = reading.trim();
    if trimmed.chars().count() < 2 {
        return None;
    }
    let mut guard = match store().lock() {
        Ok(guard) => guard,
        Err(poisoned) => poisoned.into_inner(),
    };
    guard.load();

    if let Some(entry) = guard.lookup(trimmed) {
        return Some(LearnedMatch {
            reading: entry.reading.clone(),
            surface: entry.surface.clone(),
            count: entry.count,
        });
    }

    let characters: Vec<char> = trimmed.chars().collect();
    for start in 1..characters.len().saturating_sub(1) {
        let suffix: String = characters[start..].iter().collect();
        if suffix.chars().count() < 3 {
            break;
        }
        if let Some(entry) = guard.lookup(&suffix) {
            return Some(LearnedMatch {
                reading: entry.reading.clone(),
                surface: entry.surface.clone(),
                count: entry.count,
            });
        }
    }
    None
}

/// 誤字と正解の組を学習ストアへ記録し、ファイルへ保存する。
pub fn record_learned_typo(reading: &str, surface: &str) -> bool {
    if reading.is_empty() || surface.is_empty() {
        return false;
    }
    let mut guard = match store().lock() {
        Ok(guard) => guard,
        Err(poisoned) => poisoned.into_inner(),
    };
    guard.load();
    guard.record(reading, surface);
    guard.save().is_ok()
}

/// 自動補正の明示的取り消しを学習ストアへ記録し、ファイルへ保存する。
pub fn record_typo_undo(reading: &str, surface: &str) -> u32 {
    if reading.is_empty() || surface.is_empty() {
        return 0;
    }
    let mut guard = match store().lock() {
        Ok(guard) => guard,
        Err(poisoned) => poisoned.into_inner(),
    };
    guard.load();
    let count = guard.record_undo(reading, surface);
    if count > 0 {
        let _ = guard.save();
    }
    count
}

/// 指定の補正が取り消し履歴により自動適用抑止対象かを返す。
pub fn is_auto_apply_suppressed(input: &str, candidate: &str) -> bool {
    if !super::runtime::read_learning() {
        return false;
    }
    let mut guard = match store().lock() {
        Ok(guard) => guard,
        Err(poisoned) => poisoned.into_inner(),
    };
    guard.load();
    guard.is_auto_apply_suppressed(input, candidate)
}

/// 学習済みの誤字 1 件を削除する。
pub fn forget_learned_typo(reading: &str, surface: &str) -> bool {
    let mut guard = match store().lock() {
        Ok(guard) => guard,
        Err(poisoned) => poisoned.into_inner(),
    };
    guard.load();
    guard.remove(reading, surface)
}

/// 補正学習をすべて削除する。
pub fn clear_learned_typos() -> bool {
    let mut guard = match store().lock() {
        Ok(guard) => guard,
        Err(poisoned) => poisoned.into_inner(),
    };
    guard.load();
    guard.remove_all()
}

/// 補正学習の現在のエントリ数。
pub fn learned_typo_count() -> usize {
    let mut guard = match store().lock() {
        Ok(guard) => guard,
        Err(poisoned) => poisoned.into_inner(),
    };
    guard.load();
    guard.len()
}

/// 学習ストアを読み込む (テスト用)。
#[cfg(test)]
pub(crate) fn store_for_test(path: Option<PathBuf>) -> &'static Mutex<TypoLearningStore> {
    static TEST_STORE: OnceLock<Mutex<TypoLearningStore>> = OnceLock::new();
    TEST_STORE.get_or_init(|| Mutex::new(TypoLearningStore::new(path)))
}

#[cfg(test)]
mod tests {
    use super::{LearnedTypo, TypoLearningStore};
    use std::path::PathBuf;

    fn temp_path(name: &str) -> PathBuf {
        let mut path = std::env::temp_dir();
        path.push(format!(
            "zeroconvert-ai-assist-{name}-{}",
            std::process::id()
        ));
        path
    }

    #[test]
    fn records_and_looks_up_typos() {
        let path = temp_path("record");
        let _ = std::fs::remove_file(&path);
        let mut store = TypoLearningStore::new(Some(path.clone()));
        store.load();
        store.record("きんにちは", "こんにちは");

        let entry = store.lookup("きんにちは").expect("should find entry");
        assert_eq!(entry.surface, "こんにちは");
        assert_eq!(entry.count, 1);

        store.record("きんにちは", "こんにちは");
        assert_eq!(store.lookup("きんにちは").map(|e| e.count), Some(2));
        store.record("きんにちは", "今日は");
        assert_eq!(store.lookup("きんにちは").map(|e| e.count), Some(1));
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn persists_across_reload() {
        let path = temp_path("persist");
        let _ = std::fs::remove_file(&path);
        {
            let mut store = TypoLearningStore::new(Some(path.clone()));
            store.load();
            store.record("しんずく", "新宿");
            store.save().expect("should save");
        }
        let mut reloaded = TypoLearningStore::new(Some(path.clone()));
        reloaded.load();
        assert_eq!(
            reloaded
                .lookup("しんずく")
                .map(|entry| entry.surface.clone()),
            Some("新宿".to_string())
        );
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn ignores_incomplete_entries() {
        let mut store = TypoLearningStore::new(None);
        store.record("", "こんにちは");
        store.record("きんにちは", "");
        assert!(store.is_empty());
    }

    #[test]
    fn deserializes_legacy_shape() {
        let entry = LearnedTypo {
            reading: "きんにちは".to_string(),
            surface: "こんにちは".to_string(),
            count: 3,
            updated_at_ms: 1,
        };
        let json = serde_json::to_string(&entry).expect("should serialize");
        let parsed: LearnedTypo = serde_json::from_str(&json).expect("should parse");
        assert_eq!(parsed, entry);
    }

    #[test]
    fn removing_one_typo_keeps_the_other_readings() {
        let path = temp_path("remove-one");
        let _ = std::fs::remove_file(&path);
        let mut store = TypoLearningStore::new(Some(path.clone()));
        store.load();
        store.record("きんにちは", "こんにちは");
        store.record("しんずく", "新宿");

        assert!(store.remove("きんにちは", "こんにちは"));
        assert!(store.lookup("きんにちは").is_none());
        assert_eq!(
            store.lookup("しんずく").map(|entry| entry.surface.as_str()),
            Some("新宿")
        );
        // The remaining entry is what was persisted, not just mutated in memory.
        let mut reloaded = TypoLearningStore::new(Some(path.clone()));
        reloaded.load();
        assert_eq!(reloaded.len(), 1);
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn removing_a_typo_requires_the_exact_surface() {
        let mut store = TypoLearningStore::new(None);
        store.record("きんにちは", "こんにちは");

        assert!(!store.remove("きんにちは", "今日は"));
        assert!(!store.remove("ちがう", "こんにちは"));
        assert_eq!(
            store
                .lookup("きんにちは")
                .map(|entry| entry.surface.as_str()),
            Some("こんにちは")
        );
    }

    #[test]
    fn remove_all_clears_the_file() {
        let path = temp_path("remove-all");
        let _ = std::fs::remove_file(&path);
        let mut store = TypoLearningStore::new(Some(path.clone()));
        store.load();
        store.record("きんにちは", "こんにちは");
        store.record("しんずく", "新宿");

        assert!(store.remove_all());
        assert!(store.is_empty());
        let mut reloaded = TypoLearningStore::new(Some(path.clone()));
        reloaded.load();
        assert!(reloaded.is_empty());
        // Nothing to clear twice.
        assert!(!store.remove_all());
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn two_explicit_undos_suppress_auto_apply_and_manual_adoption_re_enables_it() {
        let mut store = TypoLearningStore::new(None);
        store.loaded = true;

        assert!(!store.is_auto_apply_suppressed("きょおは", "きょうは"));
        assert_eq!(store.record_undo("きょおは", "きょうは"), 1);
        // 1 回目の取り消しではまだ長期抑止しない
        assert!(!store.is_auto_apply_suppressed("きょおは", "きょうは"));

        assert_eq!(store.record_undo("あしたのきょおは", "あしたのきょうは"), 2);
        // 2 回目の取り消しで自動適用を長期抑止（別文脈・後続付きにも効く）
        assert!(store.is_auto_apply_suppressed("きょおは", "きょうは"));
        assert!(store.is_auto_apply_suppressed("きょおはいいてんき", "きょうはいいてんき"));
        assert!(store.is_auto_apply_suppressed("あしたのきょおも", "あしたのきょうも"));
        // 無関係な語は抑止しない
        assert!(!store.is_auto_apply_suppressed("わたで", "わたし"));

        // 手動採用で取り消し履歴がリセットされ、再び自動適用可能に戻る
        store.record("きょおは", "きょうは");
        assert!(!store.is_auto_apply_suppressed("きょおは", "きょうは"));
    }

    #[test]
    fn suppression_span_normalization_keeps_minimum_context_and_persists() {
        assert_eq!(
            super::normalize_suppression_span("わたで", "わたし"),
            Some(("わたで".into(), "わたし".into()))
        );
        assert_eq!(
            super::normalize_suppression_span("あしたのきょおは", "あしたのきょうは"),
            Some(("きょお".into(), "きょう".into()))
        );

        let dir =
            std::env::temp_dir().join(format!("zerocon-typo-undo-test-{}", std::process::id()));
        let path = dir.join("ai-assist-learning.json");
        let _ = std::fs::remove_file(&path);
        {
            let mut store = TypoLearningStore::new(Some(path.clone()));
            store.loaded = true;
            assert_eq!(store.record_undo("しゅてんします", "しゅってんします"), 1);
            assert_eq!(store.record_undo("しゅてんした", "しゅってんした"), 2);
            store.save().expect("save v2 learning file");
        }
        {
            let mut reloaded = TypoLearningStore::new(Some(path.clone()));
            reloaded.load();
            assert!(reloaded.is_auto_apply_suppressed("しゅてんする", "しゅってんする"));
            assert!(reloaded.remove_all());
            assert!(!reloaded.is_auto_apply_suppressed("しゅてんする", "しゅってんする"));
        }
        let _ = std::fs::remove_dir_all(&dir);
    }
}
