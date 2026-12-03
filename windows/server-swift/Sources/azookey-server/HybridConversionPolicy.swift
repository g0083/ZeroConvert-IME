import Foundation
import KanaKanjiConverterModule

/// Default prompt left-context character cap for Zenz v3.2 / ZeroCon v4.5.
/// Expanded from 40 to 60 chars based on cap=40/60/80/100/120 empirical sweeps across
/// Standard & Nano v4.5 (zero common840 regression, best context69 Direct+AC across all
/// 4 models, and all-time-high Nano AC; override via `ZEROCON_LEFT_CONTEXT_LIMIT=80`
/// for Standard v4.5 Q8's 80-char AC peak).
let defaultExpandedLeftContextLimit = 60

func resolvedLeftContextLengthLimit(
    _ env: [String: String] = ProcessInfo.processInfo.environment
) -> Int {
    for key in ["ZEROCON_BENCH_LEFT_CONTEXT_LIMIT", "ZEROCON_LEFT_CONTEXT_LIMIT"] {
        if let raw = env[key]?.trimmingCharacters(in: .whitespacesAndNewlines),
           let parsed = Int(raw),
           parsed > 0 {
            return min(max(parsed, 16), 200)
        }
    }
    return defaultExpandedLeftContextLimit
}

/// Runtime feature gates for Phase 1 / Phase 2 hybrid conversion, session lexicon,
/// conflict-aware auto-commit calibration, and soft-anchor sliding windows.
/// All features default to enabled; `ZEROCON_HYBRID_MODE` supports ablation testing.
struct HybridConversionFeatureFlags: Equatable, Sendable {
    var enableDirectContinuation: Bool = true
    var enableHybridRerank: Bool = true
    var enableSessionLexicon: Bool = true
    var enableConflictMarginCalibration: Bool = true
    var enableSoftAnchor: Bool = true

    static func fromEnvironment(
        _ env: [String: String] = ProcessInfo.processInfo.environment
    ) -> HybridConversionFeatureFlags {
        guard let raw = env["ZEROCON_HYBRID_MODE"]?.trimmingCharacters(in: .whitespacesAndNewlines).lowercased(),
              !raw.isEmpty else {
            return HybridConversionFeatureFlags()
        }
        switch raw {
        case "off", "baseline", "0":
            return HybridConversionFeatureFlags(
                enableDirectContinuation: false,
                enableHybridRerank: false,
                enableSessionLexicon: false,
                enableConflictMarginCalibration: false,
                enableSoftAnchor: false
            )
        case "phase1":
            return HybridConversionFeatureFlags(
                enableDirectContinuation: true,
                enableHybridRerank: false,
                enableSessionLexicon: false,
                enableConflictMarginCalibration: false,
                enableSoftAnchor: false
            )
        case "phase1_cal":
            return HybridConversionFeatureFlags(
                enableDirectContinuation: true,
                enableHybridRerank: false,
                enableSessionLexicon: false,
                enableConflictMarginCalibration: true,
                enableSoftAnchor: false
            )
        case "no_soft_anchor":
            return HybridConversionFeatureFlags(
                enableDirectContinuation: true,
                enableHybridRerank: true,
                enableSessionLexicon: true,
                enableConflictMarginCalibration: true,
                enableSoftAnchor: false
            )
        case "no_rerank":
            return HybridConversionFeatureFlags(
                enableDirectContinuation: true,
                enableHybridRerank: false,
                enableSessionLexicon: false,
                enableConflictMarginCalibration: true,
                enableSoftAnchor: true
            )
        case "full", "all", "1":
            return HybridConversionFeatureFlags()
        default:
            return HybridConversionFeatureFlags()
        }
    }
}

private let sessionLexiconStopWords: Set<String> = [
    "場合", "現在", "以上", "以下", "可能", "必要", "方法", "問題", "時間",
    "自分", "人間", "日本", "世界", "社会", "生活", "関係", "結果", "状態",
    "状況", "内容", "部分", "全体", "最初", "最後", "一般", "特別", "重要",
    "非常", "実際", "基本", "具体", "直接", "自然", "自由", "同時", "最近",
    "今回", "今後", "以前", "以後", "一方", "他方", "一部", "多く", "様々",
    "今日", "昨日", "明日", "今年", "昨年", "来年", "毎日", "毎年", "当時",
    "理由", "目的", "意味", "考え", "使用", "利用", "開始", "終了", "存在",
    "確認", "対応", "実施", "発生", "変化", "増加", "減少", "影響", "原因",
    "特徴", "地域", "場所", "中心", "周辺", "付近", "歴史", "時代", "文化",
]

private func isKanjiScalar(_ value: UInt32) -> Bool {
    (0x3400 ... 0x4DBF).contains(value)
        || (0x4E00 ... 0x9FFF).contains(value)
        || (0xF900 ... 0xFAFF).contains(value)
        || (0x20000 ... 0x2FA1F).contains(value)
        || value == 0x3005
}

private func isKatakanaWordScalar(_ value: UInt32) -> Bool {
    (0x30A1 ... 0x30FA).contains(value) || value == 0x30FC
}

private func isAsciiWordScalar(_ value: UInt32) -> Bool {
    (0x41 ... 0x5A).contains(value)
        || (0x61 ... 0x7A).contains(value)
        || (0x30 ... 0x39).contains(value)
}

/// Extracts salient document/session terms from the raw (untrimmed) left context so
/// long-distance proper nouns and recurring terminology remain available to hybrid
/// dictionary reranking without extending the GPT-2 prompt past its 40-char sweet spot.
func extractSessionLexicon(
    from rawContext: String,
    maxContextChars: Int = 400,
    promptWindowChars: Int = 40,
    maxTerms: Int = 48
) -> [String: Float] {
    guard !rawContext.isEmpty else {
        return [:]
    }
    let chars = Array(rawContext.suffix(maxContextChars))
    let n = chars.count
    let beyondPromptBoundary = max(0, n - promptWindowChars)
    var lexicon: [String: Float] = [:]
    lexicon.reserveCapacity(min(maxTerms, 32))

    func record(_ term: String, weight: Float) {
        guard !term.isEmpty, !sessionLexiconStopWords.contains(term) else {
            return
        }
        if let existing = lexicon[term] {
            if weight > existing {
                lexicon[term] = weight
            }
        } else if lexicon.count < maxTerms {
            lexicon[term] = weight
        }
    }

    var kanjiLeadCounts: [String: Int] = [:]
    var kanjiSubjectCounts: [String: Int] = [:]
    var idx = 0
    while idx < n {
        guard let scalar = chars[idx].unicodeScalars.first else {
            idx += 1
            continue
        }
        let v = scalar.value
        if isKanjiScalar(v) {
            let start = idx
            idx += 1
            while idx < n, let nextV = chars[idx].unicodeScalars.first?.value, isKanjiScalar(nextV) {
                idx += 1
            }
            let runLen = idx - start
            if runLen == 1,
               start < beyondPromptBoundary,
               idx < n,
               "はがをにでとのへも".contains(chars[idx]) {
                let single = String(chars[start])
                kanjiSubjectCounts[single, default: 0] += 1
                let bonus: Float = (kanjiLeadCounts[single] ?? 0) > 0 ? 4.4 : 2.2
                record(single, weight: bonus)
            } else if (2 ... 8).contains(runLen) {
                let term = String(chars[start ..< idx])
                let weight: Float = start < beyondPromptBoundary ? 3.2 : 2.2
                record(term, weight: weight)
                if (2 ... 3).contains(runLen),
                   start < beyondPromptBoundary,
                   !sessionLexiconStopWords.contains(term) {
                    let lead = String(chars[start])
                    kanjiLeadCounts[lead, default: 0] += 1
                    let leadWeight: Float = (kanjiSubjectCounts[lead] ?? 0) > 0 ? 4.4 : 1.5
                    record(lead, weight: leadWeight)
                }
                if runLen == 4, start < beyondPromptBoundary {
                    let suffix2 = String(chars[(idx - 2) ..< idx])
                    if !sessionLexiconStopWords.contains(suffix2) {
                        record(suffix2, weight: 2.8)
                    }
                }
            }
        } else if isKatakanaWordScalar(v) {
            let start = idx
            idx += 1
            while idx < n, let nextV = chars[idx].unicodeScalars.first?.value, isKatakanaWordScalar(nextV) {
                idx += 1
            }
            let runLen = idx - start
            if (2 ... 12).contains(runLen) {
                let term = String(chars[start ..< idx])
                let weight: Float = start < beyondPromptBoundary ? 3.4 : 2.2
                record(term, weight: weight)
            }
        } else if isAsciiWordScalar(v) {
            let start = idx
            idx += 1
            while idx < n, let nextV = chars[idx].unicodeScalars.first?.value, isAsciiWordScalar(nextV) {
                idx += 1
            }
            let runLen = idx - start
            if (3 ... 20).contains(runLen) {
                let term = String(chars[start ..< idx])
                if term.unicodeScalars.contains(where: { (0x41 ... 0x5A).contains($0.value) || (0x61 ... 0x7A).contains($0.value) }) {
                    record(term, weight: 1.8)
                }
            }
        } else {
            idx += 1
        }
    }
    return lexicon
}

/// Calibrates raw model token margins with dictionary alignment and homophone competition
/// before passing them to the shared Rust auto-commit gate (`conversion_policy.rs`).
///
/// The shared Rust gate holds auto-commit whenever prefix min-margin < 1200 milli.
/// Lowering margins on non-dictionary spans or homophone-competing content words that
/// still lack sufficient right context prevents irreversible garden-path miscommits
/// (e.g. committing プレミアム車載が before 普通預金口座 is typed).
func calibrateAutoCommitMargins(
    margins: [TokenLogitMargin],
    alignedSpans: [DirectAlignedSpan],
    totalReadingCount: Int,
    previewText: String,
    homophoneRightContextMinReading: Int = 9
) -> [TokenLogitMargin] {
    guard !margins.isEmpty, !alignedSpans.isEmpty else {
        return margins
    }

    let previewChars = Array(previewText)
    var sentenceEndIndices: [Int] = []
    for (idx, ch) in previewChars.enumerated() {
        if ch == "。" || ch == "！" || ch == "？" || ch == "!" || ch == "?" {
            sentenceEndIndices.append(idx)
        }
    }

    func hasSentenceEndAfter(_ charEnd: Int) -> Bool {
        sentenceEndIndices.contains(where: { $0 >= charEnd })
    }

    var cappedRanges: [(byteStart: Int, byteEnd: Int, capMilli: Int32)] = []
    var i = 0
    while i < alignedSpans.count {
        let span = alignedSpans[i]
        if span.byteEnd > span.byteStart {
            if !span.isFromDictionary && !span.isKanaLiteral {
                // Non-dictionary / corrupted span: never auto-commit.
                cappedRanges.append((span.byteStart, span.byteEnd, 600))
            } else if span.hasStrongDictHomophone {
                let remainingAfterSpan = totalReadingCount - span.r2
                if remainingAfterSpan < homophoneRightContextMinReading && !hasSentenceEndAfter(span.s2) {
                    // Homophone-competing word still waiting for right context: hold (< 1200).
                    cappedRanges.append((span.byteStart, span.byteEnd, 1100))
                }
            }
        }
        // Hold consecutive kana-fallback runs (>= 3 chars) to prevent under-converted commits.
        if !span.isFromDictionary && span.isKanaLiteral {
            var j = i
            while j + 1 < alignedSpans.count
                && !alignedSpans[j + 1].isFromDictionary
                && alignedSpans[j + 1].isKanaLiteral {
                j += 1
            }
            if alignedSpans[j].r2 - span.r1 >= 3 && alignedSpans[j].byteEnd > span.byteStart {
                cappedRanges.append((span.byteStart, alignedSpans[j].byteEnd, 1100))
            }
            i = j + 1
        } else {
            i += 1
        }
    }

    guard !cappedRanges.isEmpty else {
        return margins
    }

    var adjusted: [TokenLogitMargin] = []
    adjusted.reserveCapacity(margins.count)
    var prevByteEnd = 0
    for margin in margins {
        var effective = margin.marginMilli
        let segStart = prevByteEnd
        let segEnd = margin.byteEnd
        for cap in cappedRanges {
            if segEnd > cap.byteStart && segStart < cap.byteEnd {
                effective = min(effective, cap.capMilli)
            }
        }
        adjusted.append(TokenLogitMargin(byteEnd: segEnd, marginMilli: effective))
        prevByteEnd = segEnd
    }
    return adjusted
}

/// Computes dynamic `inferenceLimit` for fallback `all_zenzai` conversions so long
/// compositions are not truncated mid-sentence by the legacy fixed limit of 5.
func dynamicZenzaiInferenceLimit(forReadingLength readingLength: Int) -> Int {
    guard readingLength > 0 else {
        return 5
    }
    return max(5, min(20, (readingLength + 5) / 6))
}

/// Internal sliding-window anchor for very long uncommitted compositions (e.g. when
/// auto-commit is off or temporarily held). Compresses a high-confidence stable prefix
/// into virtual left context during inference while keeping the entire text uncommitted
/// in the host editor.
struct SoftAnchorSnapshot: Equatable, Sendable {
    let reading: String
    let surface: String
    let elements: [DicdataElement]
    let minCalibratedMarginMilli: Int32
}

final class SoftAnchorWindowState {
    private static let activationMinReadingCount = 34
    private static let minAnchorReadingCount = 10
    private static let minRemainingReadingCount = 10
    private static let minStableSteps = 2
    private static let minMarginMilli: Int32 = 2200
    private static let maxSnapshots = 32
    private static let maxRecentPreviews = 4

    private var snapshots: [SoftAnchorSnapshot] = []
    private var recentPreviews: [String] = []
    private(set) var activeAnchor: SoftAnchorSnapshot?

    func reset() {
        snapshots.removeAll(keepingCapacity: true)
        recentPreviews.removeAll(keepingCapacity: true)
        activeAnchor = nil
    }

    private static func isSentenceOrClauseBoundary(prefixSurface: String, fullSurface: String) -> Bool {
        guard fullSurface.hasPrefix(prefixSurface),
              prefixSurface.count >= 4,
              fullSurface.count > prefixSurface.count,
              let lastChar = prefixSurface.last else {
            return false
        }
        if "、。！？，．!?".contains(lastChar) {
            return true
        }
        guard let nextChar = fullSurface.dropFirst(prefixSurface.count).first,
              let lastScalar = lastChar.unicodeScalars.first?.value,
              let nextScalar = nextChar.unicodeScalars.first?.value else {
            return false
        }
        let lastIsHira = (0x3041 ... 0x3096).contains(lastScalar)
        let nextIsKanjiOrKata = isKanjiScalar(nextScalar) || isKatakanaWordScalar(nextScalar)
        let prefixHasKanjiOrKata = prefixSurface.unicodeScalars.contains {
            isKanjiScalar($0.value) || isKatakanaWordScalar($0.value)
        }
        guard prefixHasKanjiOrKata && lastIsHira && nextIsKanjiOrKata else {
            return false
        }
        return "はがをにでとのへもてた".contains(lastChar)
    }

    private static func prefixMinMargin(byteLength: Int, margins: [TokenLogitMargin]) -> Int32? {
        guard byteLength > 0, !margins.isEmpty, (margins.last?.byteEnd ?? 0) >= byteLength else {
            return nil
        }
        var prevEnd = 0
        var minVal: Int32 = Int32.max
        for m in margins {
            if m.byteEnd <= prevEnd {
                return nil
            }
            if prevEnd < byteLength {
                minVal = min(minVal, m.marginMilli)
            }
            prevEnd = m.byteEnd
            if prevEnd >= byteLength {
                break
            }
        }
        return minVal == Int32.max ? nil : minVal
    }

    /// Resolves a reusable or newly-promoted internal anchor for `previewHiragana`.
    func resolveAnchor(for previewHiragana: String) -> SoftAnchorSnapshot? {
        let totalLen = previewHiragana.count
        if let existing = activeAnchor {
            if !previewHiragana.hasPrefix(existing.reading)
                || totalLen - existing.reading.count < Self.minRemainingReadingCount {
                activeAnchor = nil
            }
        }
        guard totalLen >= Self.activationMinReadingCount else {
            return activeAnchor
        }
        // Check if we can promote a longer stable anchor.
        let currentAnchorLen = activeAnchor?.reading.count ?? 0
        var best: SoftAnchorSnapshot? = activeAnchor
        for snap in snapshots {
            guard snap.reading.count > currentAnchorLen,
                  snap.reading.count >= Self.minAnchorReadingCount,
                  totalLen - snap.reading.count >= Self.minRemainingReadingCount,
                  previewHiragana.hasPrefix(snap.reading),
                  snap.minCalibratedMarginMilli >= Self.minMarginMilli else {
                continue
            }
            var stable = 0
            for prev in recentPreviews.reversed() {
                if prev.hasPrefix(snap.surface) && prev.count > snap.surface.count {
                    stable += 1
                } else {
                    break
                }
            }
            guard stable >= Self.minStableSteps else {
                continue
            }
            if let latest = recentPreviews.last,
               Self.isSentenceOrClauseBoundary(prefixSurface: snap.surface, fullSurface: latest) {
                if best == nil || snap.reading.count > best!.reading.count {
                    best = snap
                }
            }
        }
        activeAnchor = best
        return best
    }

    func recordObservation(
        reading: String,
        surface: String,
        elements: [DicdataElement],
        calibratedMargins: [TokenLogitMargin]
    ) {
        guard !reading.isEmpty, !surface.isEmpty else {
            return
        }
        if recentPreviews.last != surface {
            recentPreviews.append(surface)
            if recentPreviews.count > Self.maxRecentPreviews {
                recentPreviews.removeFirst(recentPreviews.count - Self.maxRecentPreviews)
            }
        }
        // Prune snapshots inconsistent with the current reading.
        snapshots.removeAll { !reading.hasPrefix($0.reading) }
        guard reading.count >= Self.minAnchorReadingCount,
              !elements.isEmpty,
              let minMargin = Self.prefixMinMargin(byteLength: surface.utf8.count, margins: calibratedMargins),
              minMargin >= Self.minMarginMilli else {
            return
        }
        let candidateSnap = SoftAnchorSnapshot(
            reading: reading,
            surface: surface,
            elements: elements,
            minCalibratedMarginMilli: minMargin
        )
        if let idx = snapshots.firstIndex(where: { $0.reading.count == reading.count }) {
            snapshots[idx] = candidateSnap
        } else {
            snapshots.append(candidateSnap)
            if snapshots.count > Self.maxSnapshots {
                snapshots.removeFirst(snapshots.count - Self.maxSnapshots)
            }
        }
    }
}

func prependSoftAnchor(
    _ anchor: SoftAnchorSnapshot,
    to candidate: Candidate,
    fullReadingCount: Int
) -> Candidate {
    Candidate(
        text: anchor.surface + candidate.text,
        value: candidate.value,
        composingCount: .surfaceCount(fullReadingCount),
        lastMid: candidate.lastMid,
        data: anchor.elements + candidate.data,
        isLearningTarget: candidate.isLearningTarget
    )
}

func combineSoftAnchorMargins(
    anchor: SoftAnchorSnapshot,
    tailMargins: [TokenLogitMargin]
) -> [TokenLogitMargin] {
    let anchorBytes = anchor.surface.utf8.count
    guard anchorBytes > 0, !tailMargins.isEmpty else {
        return []
    }
    var combined: [TokenLogitMargin] = [
        TokenLogitMargin(byteEnd: anchorBytes, marginMilli: anchor.minCalibratedMarginMilli)
    ]
    combined.reserveCapacity(1 + tailMargins.count)
    for margin in tailMargins {
        combined.append(
            TokenLogitMargin(
                byteEnd: anchorBytes + margin.byteEnd,
                marginMilli: margin.marginMilli
            )
        )
    }
    return combined
}
