# ひらがな残留の原因調査・救済強化・自動確定境界の改善

> [!NOTE]
> **状態**: 実装済み（2026-12-07・共有エンジンおよび自動確定ポリシーはコミット `2ebe2f2` で反映済み。CPU チューニングの `direct_model_first` 保護は作業ツリー適用済み・別作業と合流予定）
> **現行仕様・実装先**: [`windows/scripts/converter_patch.py`](../../windows/scripts/converter_patch.py)、[`windows/crates/shared/src/conversion_policy.rs`](../../windows/crates/shared/src/conversion_policy.rs)、[`windows/crates/shared/src/cpu_tuning.rs`](../../windows/crates/shared/src/cpu_tuning.rs)、[`android/app/src/main/java/com/zeroconvert/ime/engine/RuntimeThreadTuner.kt`](../../android/app/src/main/java/com/zeroconvert/ime/engine/RuntimeThreadTuner.kt)、[`docs/windows-conversion-logic.md`](../windows-conversion-logic.md)

## 1. 背景とスコープ

メインモデルの置き換えを行わず、現行モデル（Nano v4.5 IQ4_NL 等）のままで「変換時にひらがなが残ってしまう現象（under-conversion）」の根本原因を特定し、共有エンジン・自動確定ポリシー・CPU チューニングの救済力を強化した記録。

## 2. 調査で特定した根本原因

タイムアウトによるリランキング失敗ではなく、次の 4 要因が複合していた。

1. **Direct Greedy 出力に対する Viterbi 差分救済の不足**
   - `enableHybridRerank` は学習統合ではなく Direct Greedy の品質補完用（学習・ユーザー辞書統合は生成前後の別経路で処理）。
   - 長文 1,000 文（`hn_stage2_preverified.jsonl`）の調査では、ひらがな残留 107 文のうち 68 文で並列 Viterbi Top-1（候補 2 位）に正しい漢字候補が存在していたにもかかわらず、リランク候補へ反映されていなかった。
2. **CPU 自動チューニングによる `direct_model_first: false` へのフォールバック**
   - [`cpu_tuning.rs`](../../windows/crates/shared/src/cpu_tuning.rs) と [`RuntimeThreadTuner.kt`](../../android/app/src/main/java/com/zeroconvert/ime/engine/RuntimeThreadTuner.kt) が `direct_model_first = true / false` をレイテンシ（`mean_ns`）のみで比較していた。
   - 軽量モデル（42 MiB 未満）で `false` が数%速く計測されると辞書先行へ切り替わり、Direct Model-First・Viterbi 救済・自動確定用の `topTokenMargins` ガードがすべて無効化され、Windows 実入力で 13〜25 文字の連続ひらがな残留を引き起こしていた。
3. **自動確定（Auto-Commit）の早確定による単語途中切断・文脈分断**
   - [`conversion_policy.rs`](../../windows/crates/shared/src/conversion_policy.rs) で読点 `、` が句点 `。` と同一条件（`remaining >= 3, stable >= 2`）で確定されており、並列文脈や節先頭が右文脈不足のまま切れていた。
   - Fast モードで漢字直後の単一ひらがな境界（例: `古典文が`）が `stable >= 2` で確定され、`古典文が` | `くやれきしてきな` のように単語途中で切断されていた。
4. **複合語ガード・補助動詞ガード・全角カタカナエコーの抜け**
   - `extractViterbiUnderconvHunks` の `!containsKanji(baseSurface)` が共通前後トリム前に走っていたため、漢字混じり複合語（`くみ合わせる`・`引きつけ`・`かず多く`・`あおぞら文庫` 等）のひらがな部分が救済対象外になっていた。
   - 補助動詞のひらがな優先リスト（`来る/見る/置く/行く/居る` 等）が直前 `て/で` 以外の本動詞まで一律にブロックしていた。
   - モデルが入力プロンプト（全角カタカナ）をそのままエコー出力した場合、`isKanaLiteral` 判定により OOV 救済とひらがな救済の両方をすり抜けていた。

## 3. 実施した修正

### 3.1 共有変換エンジン（[`windows/scripts/converter_patch.py`](../../windows/scripts/converter_patch.py)）
- **Viterbi Top-1 読みアライン差分ハンク救済**: `extractViterbiUnderconvHunks` と Section 2.5（複合候補生成＋`viterbiUnderconvRescueBonus = +2.0`、上限 `+6.0`）を追加。
- **過剰漢字化ガード**: `preferHiraganaReadings`・`overKanjiGuardSurfaces` および活用語幹＋後続送り仮名結合チェックを追加。
- **漢字混じり複合語の救済許可**: `!containsKanji` チェックを `trimHead` / `trimTail` 後の `coreBase` へ移動し、複合語のひらがな側のみを救済可能にした。
- **補助動詞ガードの `て/で` 限定**: `auxiliaryPreferHiraganaReadings` / `auxiliaryOverKanjiGuardSurfaces` を分離し、直前文字が `て` または `で` の場合のみ適用。
- **全角カタカナプロンプトエコー遮断**: `isKatakanaPromptEcho` を `finalizeDirectZenzaiResultHybrid` へ追加し、漢字・ひらがなゼロの長文カタカナ出力かつ通常 Viterbi 候補に漢字／ひらがなが含まれる場合は通常経路へフォールバック。
- ユニットテスト: [`windows/scripts/test_converter_patch.py`](../../windows/scripts/test_converter_patch.py) へ新シンボルの検証を追加。

### 3.2 共有自動確定ポリシー（[`windows/crates/shared/src/conversion_policy.rs`](../../windows/crates/shared/src/conversion_policy.rs)）
- 句点（`is_japanese_sentence_end_punctuation_char`）と読点（`is_japanese_comma_punctuation_char`）を分離。
  - 句点: 従来の早期確定条件（`total >= 10, commit >= 5, remaining >= 3, stable >= 2, margin >= 1500`）を維持。
  - 読点: Fast は `total >= 12, commit >= 5, remaining >= 5, stable >= 3, margin >= 1600`、Standard は `total >= 13, commit >= 5, remaining >= 6, stable >= 3, margin >= 1800` へ引き上げ。
- Fast モードで漢字／カタカナ直後の単一ひらがな境界（`is_single_hiragana_after_kanji_or_katakana`）に当たる場合は `total >= 12, commit >= 5, remaining >= 5, stable >= 3` を要求し、単語途中切断を防止。

### 3.3 CPU 自動チューニングの `direct_model_first` 保護（作業ツリー適用済み）
- [`windows/crates/shared/src/cpu_tuning.rs`](../../windows/crates/shared/src/cpu_tuning.rs)（`CURRENT_TUNING_VERSION = 4`）および [`android/app/src/main/java/com/zeroconvert/ime/engine/RuntimeThreadTuner.kt`](../../android/app/src/main/java/com/zeroconvert/ime/engine/RuntimeThreadTuner.kt)（`TUNING_SCHEMA_VERSION = 7`）で、42 MiB 未満の軽量モデルは `direct_model_first = true` のみを候補とするよう変更。

## 4. 検証結果

### ユニットテスト
- `python -m unittest windows/scripts/test_converter_patch.py`: 29 / 29 PASS
- `cargo test -p shared --lib`: 121 passed / 0 failed
- Android `:rebuilt:testDebugUnitTest`（[`RuntimeThreadTunerTest.kt`](../../android/app/src/test/java/com/zeroconvert/ime/RuntimeThreadTunerTest.kt) 含む）: PASS

### ベンチマーク・実入力 E2E（Nano v4.5 IQ4_NL CPU）

| 評価項目 | 修正前 | 修正後 |
| :--- | :--- | :--- |
| `val_uc40`（40 文） | exact 30.0% (12/40), `uc_err=19`, `over_err=0` | exact 47.5% (19/40), `uc_err=11`, `over_err=0`（p50 53.7ms） |
| `modern180`（180 文） | exact 70.6% (127/180) | exact 72.8% (131/180)（p50 37.6ms） |
| `uc90`（90 文・過剰漢字化ガード含む） | exact 72.2%, `over_err=5` | exact 71.1%, `over_err=5`（悪化なし） |
| `hn_stage2_preverified`（長文 1,000 文） | exact 32.6%, ひらがな残留 107 文（4文字以上 13 文） | exact 36.1%, 残留 75 文（4文字以上 1 文） |
| Windows 実入力 E2E（10 ケース・`human`・AC Fast） | 13 文字 / 25 文字 / 9 文字の連続ひらがな残留が発生 | 3 件の連続ひらがな残留すべて解消 |
| Android 実機 E2E（10 ケース・`human`・`com.zeroconvert.ime`） | 旧 `prior` APK で `ac_nukadoko` 全カタカナ化 | 全カタカナ化解消、`手段を取って`・`数多くの神々` を正常変換 |
| 自然な日本語 60 文（日常・仕事・技術・暮らし・感想、注目動詞 170 語） | 新規作成（`artifacts/natural_verb_eval_60.jsonl`） | 一括: 動詞ひらがな残留 1 件（`ざるにあげて`） / インクリメンタル AC-Fast・Standard（20 文）: 0 件 |

※ Standard v4.5 IQ4_NL CPU でも 4 スイート（`val_uc40` / `uc90` / `modern180` / `common840`）で退行なしを確認済み。

## 5. 残課題・引き継ぎ事項

- `cpu_tuning.rs` / `RuntimeThreadTuner.kt` / `RuntimeThreadTunerTest.kt` の `direct_model_first` 保護は、同ファイル内のタイポ用スレッドチューニング変更と合わせてコミットする。
- 自然な日本語 60 文では普通の動詞のひらがな残留はほぼ解消しており、残りの誤変換の主因は小型モデル特有の同音異義語・カタカナ語（例: `レイテンシ -> 冷天使`、`メモリ -> 目盛り`、`ラストシーン -> ラスト死因`）へ移行している。実運用で新たなひらがな残留事例が見つかった場合は `artifacts/natural_verb_eval_60.jsonl` へ追加して回帰確認する。
