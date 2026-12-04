# 入力バッファ（ComposingText / InputLedger）統一 実装計画

## 1. 背景と目的

現在、ZeroConvert-IME の変換コア（`windows/server-swift` + `AzooKeyKanaKanjiConverter`）および補正・判定ポリシー（`windows/crates/ai-assist`, `windows/crates/shared`）は Windows と Android で単一ソースを共有している。

一方で、その上位にある「未確定入力バッファの保持・編集・復元」は両 OS で異なるモデルとして別実装になっている。

| 項目 | Windows（現行） | Android（現行） |
| :--- | :--- | :--- |
| モデル | 操作ログ・増分ミューテーション型（`InputLedger` + サーバー側 Swift `composingText`） | 要素列スナップショット型（Kotlin `ComposingText.kt`） |
| 表現力 | `Append` / `Remove` / `MoveCursor` / `DeleteForward` + `ROMAN2KANA` / `DIRECT`（`CompositionSeparator` / `FROZEN` なし） | `CharPiece \| CompositionSeparator` × `ROMAN2KANA \| DIRECT \| FROZEN` + カーソル位置 |
| ローマ字展開 | サーバー側 Swift のみ（1箇所） | Kotlin 側 `DefaultRomanToKana.kt` + Swift 側の二重実装（不一致ガードあり） |
| 主な課題 | `raw_input` / `raw_hiragana` / `InputLedger` の三重管理。大文字境界（PR #24, #34）やタイポ補正の差分復元（PR #35）でズレや特殊パッチ（`ShrinkTextDirect` 等）が発生しやすい | Swift 側とローマ字規則がズレるリスク。ホスト側 `CorrectionSession.kt` と Windows `typo.rs` で差分復元・表示ロジックが二重化 |

本計画の目的は、**入力バッファの状態表現・編集・境界制御・タイポ補正の差分復元を Rust 共通層（`shared::composing_buffer`）へ 1 本化し、OS 間の挙動差を構造的に解消すること**である。

---

## 2. 前提条件（本実装の前に完了すべき項目）

本計画は `ipc_service.rs`, `typo.rs`, `composition.rs`, `azookey_server.swift`, `CorrectionSession.kt` など広範囲に触れるため、以下の先行修正・整理を先に完了・マージしてから着手する。

1. **PR #35 (`fix/windows-typo-correction-revert-and-display`)**: Windows の補正済み表示統一・`InputLedger` 差分復元・クリック戻し対応の実機確認とマージ。
2. **PR #36 (`fix/block-tail-append-auto-typo-correction`)**: 末尾への未入力文字追加による二重入力防止の検証とマージ。
3. **PR #37 (`refactor/unify-typo-correction-entry-and-policy`)**: タイポ補正の単一エントリポイント化と読み・表示ポリシー共通化のマージ。
4. **PR #38 (`refactor/cleanup-android-legacy-kotlin-assist`)**: Android の未使用レガシー Kotlin 補正コード削除のテスト確認とマージ。
5. その他、現在優先対応中のバグ修正や機能変更を先に `main` へ取り込み、コンフリクトの少ない状態を作る。

---

## 3. 目標アーキテクチャ

### 3.1 統一する層と OS ごとに残す層の分離

- **100% 統一する層（Rust `windows/crates/shared/src/composing_buffer.rs`）**
  - 要素列データモデル: `InputElement { piece: Char(char) | Separator, style: Roman2Kana | Direct | Frozen }` とカーソル位置。
  - 編集操作: カーソル位置での挿入・後方削除・前方削除・カーソル移動・接頭辞確定（`prefix_complete`）。
  - 境界ルール: 末尾 `n` の直後に `DIRECT` 文字（大文字等）が入る際の `CompositionSeparator` 自動挿入。
  - タイポ補正セッション操作: 補正適用時の先頭要素スナップショット保持、追従補正時の初回原文引き継ぎ、打ち進め後の差分復元（先頭要素 + `Separator` + 後続要素）。
- **OS ごとに薄く残す層（トランスポート・実行制御のみ）**
  - **Windows**: TSF DLL と `azookey-server.exe` が別プロセスのため Named Pipe gRPC でやり取りする。サーバー側で「前回の要素列の末尾に 1 要素追加されただけ」を検知し、Swift 側の増分変換キャッシュを活かす高速パスへ自動振り分けする。
  - **Android**: 同一プロセス内で動作するため、軽量なハンドル型 JNI（JSON を介さないプリミティブ引数）で Rust `ComposingBuffer` を直接操作し、バックグラウンド変換の `requestEpoch` キャンセル制御を維持する。

### 3.2 パフォーマンス要件（両 OS とも劣化させない設計）

- **Windows 側の増分キャッシュ維持**:
  - 毎回 `clear_text()` + 全要素再投入を行うと `AzooKeyKanaKanjiConverter` の内部キャッシュが破棄され、通常打鍵のレイテンシが悪化する。
  - サーバー側で「直前の要素列との共通接頭辞比較」を行い、純粋な末尾 1 要素追記の場合は既存の増分 `insertAtCursorPosition` パスを通り、補正・戻し・途中カーソル編集・大文字境界変更のときのみ要素列から再構築する。
- **Android 側の UI スレッド 0ms 応答維持**:
  - 毎打鍵の読み表示更新で JSON シリアライズ + JNI 往復を行うと GC とパース負荷が乗る。
  - Rust 側にバッファインスタンスのハンドル（`u64` / ポインタ）を持ち、`append(handle, codepoint, style) -> String` / `deleteBackward(handle, count)` のようなプリミティブ JNI とすることで、1 打鍵あたり数マイクロ秒に収める。

---

## 4. 段階的実装ロードマップ

各フェーズは独立した PR として分割・検証・リリースできる構成とする。

### Phase 1: Swift 側の要素列スナップショット入口の共通化
- **目的**: Windows と Android が Swift 変換コアへ渡す要素列構築ロジックを 1 箇所にする。
- **主な作業**:
  - `engine/swift/AndroidBridge.swift`（300–322行付近）にある「`InputElement` 列（`ROMAN2KANA` / `DIRECT` / `FROZEN` / `Separator`）+ カーソルから `ComposingText` を構築する処理」を `windows/server-swift/Sources/azookey-server/azookey_server.swift` の共通関数として抽出する。
  - `windows/crates/shared/service.proto` に `CompositionSeparator` および `FROZEN` スタイルを表現できる要素列スナップショット RPC（または `ReplaceCompositionRequest` の拡張）を追加する。
  - Windows サーバー側（`windows/crates/server/src/main.rs`）で新プロトコルを受信し、前回要素列との差分判定（末尾 1 要素追記なら増分パス、それ以外は共通要素列構築）を実装する。
- **完了条件**: 既存の Windows / Android テストがすべて通過し、要素列スナップショット経由で `あんAをさいようする` や `CompositionSeparator` を含む入力が Windows サーバーでも再現できること。

### Phase 2: 共通 Rust `ComposingBuffer` の実装とゴールデンテスト整備
- **目的**: 入力バッファの編集・境界・補正差分復元ロジックを単一ソース化する。
- **主な作業**:
  - `windows/crates/shared/src/composing_buffer.rs` を新規作成し、`engine/rust/src/lib.rs` からもモジュール公開する。
  - 以下の操作とテストを実装する:
    - `insert_at_cursor`, `delete_backward`, `delete_forward`, `move_cursor`, `prefix_complete`
    - 末尾 `n` + `DIRECT` 大文字入力時の `CompositionSeparator` 自動挿入
    - タイポ補正の適用・2回目以降の初回原文保持・打ち進め後の差分復元
  - 両 OS で過去に発生した回帰ケース（`あんAをさいようする`、大文字連続入力、途中カーソル編集、補正後追記からの `Esc` / 戻す、削除連打）を `shared` のユニットテストとして網羅する。
- **完了条件**: `cargo test --manifest-path engine/rust/Cargo.toml` および Windows 側 `cargo test -p shared` で全ケースが通過すること。

### Phase 3: Windows クライアントの `InputLedger` から `ComposingBuffer` への移行
- **目的**: Windows クライアントの三重状態管理（`raw_input` / `raw_hiragana` / `InputLedger`）と場当たり的な境界パッチを解消する。
- **主な作業**:
  - `windows/crates/client/src/engine/ipc_service.rs` の `InputLedger` を `shared::composing_buffer::ComposingBuffer` ベースへ置き換える。
  - `windows/crates/client/src/engine/composition/typo.rs` の補正適用・追従補正・戻し処理を `ComposingBuffer` の共通 API へ委譲する。
  - `windows/crates/client/src/engine/composition.rs` の `ShrinkTextDirect` のような大文字境界用特殊アクションを整理する。
  - `pending_append.rs`（非同期追記）と `ComposingBuffer` の整合性を保ち、通常追記の体感速度を維持する。
- **完了条件**: Windows クライアントの全テスト（`composition/tests/*`, `ipc_service`, `typo`）通過、および Windows 実機での高速打鍵・補正・大文字混在入力の検証完了。

### Phase 4: Android 側のハンドル型プリミティブ JNI 接続と Kotlin バッファ整理
- **目的**: Android 側の `ComposingText.kt` / `DefaultRomanToKana.kt` / `CorrectionSession.kt` の重複要素操作を解消する。
- **主な作業**:
  - `engine/native/shared_jni.cpp` と `engine/rust/src/bridge.rs` にハンドル型のプリミティブ JNI（JSON 不使用）を追加し、UI スレッドから低オーバーヘッドで `ComposingBuffer` を操作できるようにする。
  - `CorrectionSession.kt` の差分復元ロジック（`buildDifferentialRevertElements` 等）を共通 Rust バッファへ委譲する。
  - `android/app/src/main/java/com/zeroconvert/ime/azookey/input/` 配下（`ComposingText.kt`, `DefaultRomanToKana.kt`, `InputTable.kt`, `InputPiece.kt`）の段階的な縮小・廃止を進める。
- **完了条件**: Android ユニットテスト（`:rebuilt:testDebugUnitTest`）および実機 APK での打鍵レイテンシ・タッチバイアス・フリック・タイポ補正・戻し挙動の検証完了。

---

## 5. 主な対象ファイル一覧

- **共通層**:
  - `windows/crates/shared/src/composing_buffer.rs`（新規）
  - `windows/crates/shared/service.proto`
  - `engine/rust/src/lib.rs`, `engine/rust/src/bridge.rs`
  - `engine/native/shared_jni.cpp`
- **Swift 変換コア**:
  - `windows/server-swift/Sources/azookey-server/azookey_server.swift`
  - `engine/swift/AndroidBridge.swift`
- **Windows 側**:
  - `windows/crates/server/src/main.rs`
  - `windows/crates/client/src/engine/ipc_service.rs`
  - `windows/crates/client/src/engine/composition.rs`
  - `windows/crates/client/src/engine/composition/typo.rs`
  - `windows/crates/client/src/engine/composition/pending_append.rs`
- **Android 側**:
  - `android/app/src/main/java/com/zeroconvert/ime/ZeroConvertInputMethodService.kt`
  - `android/app/src/main/java/com/zeroconvert/ime/assist/CorrectionSession.kt`
  - `android/app/src/main/java/com/zeroconvert/ime/azookey/input/*.kt`

---

## 6. 検証計画と受け入れ基準

1. **機能パリティ（Windows / Android 共通ゴールデンケース）**
   - `ann` + `Shift+A` + `wosaiyousuru` → `あんAをさいようする`（`n` の保持と `A` の `DIRECT` 維持）
   - 補正適用 → 後続追記（大文字 `DIRECT` を含む）→ 戻し操作で初回原文と元の `InputStyle` が完全復元されること
   - 2回連続で自動補正（追従補正 / 2nd typo）が走った後の戻し操作で初回原文へ戻ること
   - 途中カーソル移動後の挿入・削除・確定で左右の要素スタイルが壊れないこと
2. **パフォーマンス基準**
   - Windows: 通常 1 文字追記時にサーバー側で増分キャッシュが維持され、`server-performance.tsv` 上の変換レイテンシが移行前と同等以内であること。
   - Android: 毎打鍵の読み更新（プリミティブ JNI）が 1ms 未満で完了し、高速連打時の `requestEpoch` キャンセルが正常に機能すること。
3. **ビルド・テスト**
   - `cargo test --manifest-path engine/rust/Cargo.toml`
   - Windows 実機での `cargo test` および TSF 実入力テスト
   - Android `:rebuilt:testDebugUnitTest` および実機 APK 動作確認
