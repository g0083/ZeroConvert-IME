# ZeroConvert-IME エージェントガイド

## 目的・現在地

- Windows版 azooKey を基盤に、zenz系の独自 ZeroCon Model を利用し、変換操作を減らす日本語IMEを開発する（開発方針はユーザー指定）。
- コードにはライブ変換、安定した先頭部分の自動確定、メインモデル統合のタイポ補正、先読み、確定後予測、英字補完・学習、ローカル翻訳、設定UIが存在する。実装の存在と実IME上での動作品質を区別して扱う。
- Windowsが開発の基準。共有エンジン（`engine/`）、Android実装（`android/`）、ブラウザ版（`web/`）、モデル学習・評価も同居するが、Windowsの修正時に一括探索しない。

## 最初に見る場所

- ルートのGit管理先は `https://github.com/g0083/ZeroConvert-IME.git`（`origin`）。Windowsソースは `windows/`、共有エンジンは `engine/`、Androidは `android/`、ブラウザ版は `web/`。ルートのGitで管理する。
- `windows/` の作業には、その配下の [AGENTS.md](windows/AGENTS.md) と必要な開発手順も適用する。
- `android/` の作業には、その配下の [AGENTS.md](android/AGENTS.md)、`engine/` の作業には [engine/AGENTS.md](engine/AGENTS.md) と [Android開発手順](docs/android-development.md) を適用する。Windows用のビルド・適用スクリプトやスキルをAndroidへそのまま流用しない。
- 評価（公開用）は `benchmarks/`、共有データは `data/`。モデル学習・研究は内部で管理する。
- モデルは `artifacts/models/`、学習出力は `artifacts/checkpoints/`、評価結果・ログは `artifacts/results/` / `artifacts/logs/`。いずれもGit対象外。
- `scratch/` は旧チェックアウト・実験保管先でGit対象外。`scratch/batao_src/` は移行前の保全用であり、今後の編集先ではない。ローカル履歴バックアップは `.local/migration-backup/`。既存の実行環境 `ZeroConvertIME-windows/` もGit対象外で保持する。
- 外部依存はルートの `.gitmodules` で固定。Android llama.cppの独自変更は `patches/llama.cpp/` に保存し、`scripts/setup-dependencies.ps1` で適用する。
- ドキュメント全体の索引は [docs/README.md](docs/README.md)、構造・データフロー・設定・コマンドは [docs/architecture.md](docs/architecture.md)、症状別の探索先・詳細なファイル一覧は [docs/file-map.md](docs/file-map.md)。

## ドキュメント・レポートの配置原則

詳細な作成・更新・リンク規約は [ドキュメント作成・管理ルール](docs/documentation-guide.md) を参照する。公開面は性能の結果のみを記載し、詳細は（内部）に保存する。

- **`docs/`（現行仕様・運用ガイド）**: システム設計、アーキテクチャ、セットアップ・開発手順など、継続的に参照・保守される恒久文書のみを配置する（一覧: [docs/README.md](docs/README.md)）。
  - `docs/investigations/`: 個別機能の設計メモ、実装計画（冒頭に状態を明記）、特定バージョンでの不具合解析などを配置する（一覧: [docs/investigations/README.md](docs/investigations/README.md)）。
- **`reports/`（実験・検証・過去の進捗レポート）**: スナップショット的な記録、実験結果、移行フェーズの記録などをサブディレクトリに分類して格納する（一覧: [reports/README.md](reports/README.md)）。新規レポートを `reports/` や `docs/` の直下に散らかさない。
  - `reports/models/`: ZeroCon Model の性能比較レポート（公開用）
  - `reports/port-history/`: Android移植の各ステージ進捗記録（stage2〜10等）や過去の監査ドキュメント
  - `reports/web/`: ブラウザ版パリティ検証記録、外部向け紹介HTMLや技術比較ページ
- **一時ファイル・ログの管理**:
  - 実験結果JSONやビルド・評価ログは `artifacts/results/` や `artifacts/logs/` を利用する。
  - ルートやソースディレクトリ直下に一時ログ（`*.log`）や差分テキストを放置しない。不要になった一時ファイルは速やかに掃除する。

## 中核ファイル（パスは Windows ソースルートから）

| ファイル | 責務 |
| --- | --- |
| `crates/client/src/engine/composition.rs` | 入力状態、ライブ変換、自動確定、アシスト表示・採用 |
| `crates/server/src/main.rs` | 変換RPC、Swift FFI、アシスト候補追加、確定通知 |
| `crates/server/src/ai_assist/mod.rs` | Rust側のタイポ補正・先読み生成 |
| `server-swift/Sources/azookey-server/azookey_server.swift` | 辞書・Zenzai変換、文脈・設定適用 |
| `crates/shared/src/lib.rs` | 共通設定、候補ID、セッション別IPC名 |

## 変更の原則

- **共有エンジン優先（Shared-Engine-First）**: 入力バッファ（`composing_buffer`）・ローマ字展開・境界規則・変換/自動確定ポリシー・タイポ補正・先読み・学習ポリシー・英字補完・セッション制御などのプラットフォーム非依存ロジックは、Windows/Android で二重実装せず共有層（`windows/crates/shared/src/`、`windows/crates/ai-assist/`、`windows/server-swift/Sources/azookey-server/`、`engine/rust/`）へ単一ソースで実装する。
- **ホスト層の責務限定**: Windows（`windows/crates/client/`）および Android（`android/`）のホスト実装は、TSF / `InputConnection`・UI 描画・タッチ/フリック検知・スレッド/IPC/JNI トランスポート・OS 固有設定など薄いアダプタに留める。やむを得ずホスト側へロジックを置く場合は、共有化できない理由を設計メモまたはコメントに明記する。
- **ホットパスの性能維持**: 共有層を毎打鍵経路から呼ぶ場合、Android は JSON 非経由のプリミティブハンドル JNI（`NativeComposingBuffer` 方式）、Windows は増分キャッシュを維持する差分 fast-path を採用し、共通化によるレイテンシ劣化を起こさない。
- Rustは既存の `rustfmt`、各言語は周辺の命名・構造に合わせる。入力・TSFコールバック・候補更新経路に、待機・同期I/O・無制限の処理を増やさない。
- 入力順序、読み、未確定ローマ字、文字数、候補ID、文脈を別々に扱う。タイポ補正と先読みの優先順、通常候補の非破壊性を保つ。
- 設定変更はRust定義、TypeScript定義・既定値、設定画面、Swift受け渡し、配布初期設定の整合を確認する。
- 実行バイナリとソースが一致するとは限らない。モデル名・設定・ポート・実行パスを確認してから不具合を判断する。
- 配布DLL/EXE、モデル重み、ビルド出力、依存取得物を直接修正しない。生成元と例外的な調査対象は詳細文書を参照。
- 既存の `patch_*.py` や実験スクリプトを修正手順とみなして無条件に実行しない。

## ソース保全と反映経路

- 利用者向けの正本は [開発・反映・Gitの手順](docs/development-workflow.md)。毎回、作業前後のブランチ・既存差分・新規ファイルを確認する。未コミットの変更をGitに保存済みと報告しない。
- 作業フォルダをきれいにする目的で `git reset` / `restore` / `clean` / `stash` を自動実行しない。依頼された復元では対象・退避・復元元を具体的に確認する。未コミット変更のある共有フォルダを別チャットのためにブランチ切替しない。
- 独立した並行作業は別worktreeか順次作業にする。このPCの試験IMEへの適用担当は一つにし、複数チャットから同時にビルド・適用しない。
- 通常のWindows変更反映はルートの `Build-Trial.bat` が増分ビルドと自動適用まで行う。続けて `Apply-Trial.bat` を実行しない。TSF DLL更新後は入力アプリを開き直して確認する。
- 配布確認は `Build-Package.bat` → そのフォルダを指定して `Apply-Trial.bat -PackageDirectory ...` → 実IME確認 → 同じフォルダを指定して `Build-Installer.bat -PackageDirectory ...`。ソース編集・Git保存・ビルド・適用・梱包を区別する。
- Androidはソース修正→Gradleテスト/lint/APK作成→依頼された対象端末への更新→実IME確認→最終署名済みの同じAPKを確認・配布する。APK作成だけで端末更新済みとしない。署名不一致や版の逆行を、無断アンインストール・データ消去で回避しない。
- コミット・pushはユーザーの承認済み範囲に従う。未承認なら対象差分を整理して未保存であることを報告し、checkpoint/stashを通常履歴の代用にしない。バイナリ・重み・個人設定は既存のGit除外を維持する。

## タスク完了条件

- 変更した層に対応するビルド・テスト・lintを実施し、コマンドと結果、未実施なら理由を報告する。文書のみなら参照パス・内容・変更範囲を確認する。
- IME動作の修正は、問題の打鍵・削除・カーソル移動・確定/取消を順に再現し、対応する回帰テストとWindows上の確認を行う。モデル単体の正答率で実IMEの成功を代用しない。
- 精度の変更は、タイポの取りこぼし・正常入力の誤補正・先読みの妥当性・遅延を比較し、モデルと設定を記録する。
- 無関係な既存変更・ユーザー設定・学習履歴を保持する。探索先や実行手順が変われば該当文書を更新する。
- 完了時は、ソース編集・テスト・ビルド・実IMEへの適用・入力アプリでの確認・インストーラー・Git保存の実施範囲を明確にする。「ソースを直した」だけで実IMEやインストーラーも更新されたと扱わない。

## 目指す状態

ユーザーの意図する、変換操作を必要としない快適なWindows IMEへ近づける。現在の重点はタイポ補正の安定動作と先読み精度の改善。達成済みの品質基準や数値目標は、この文書では設定しない。
