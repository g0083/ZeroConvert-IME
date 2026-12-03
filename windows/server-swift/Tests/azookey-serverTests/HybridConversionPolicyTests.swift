import Foundation
import KanaKanjiConverterModule
import Testing
@testable import azookey_server

private func makeTestElement(word: String, ruby: String) -> DicdataElement {
    DicdataElement(
        word: word,
        ruby: ruby,
        cid: CIDData.一般名詞.cid,
        mid: MIDData.一般.mid,
        value: -4.0
    )
}

@Test func resolvedLeftContextLengthLimitDefaultsAndOverrides() {
    #expect(resolvedLeftContextLengthLimit([:]) == 60)
    #expect(resolvedLeftContextLengthLimit(["ZEROCON_LEFT_CONTEXT_LIMIT": "80"]) == 80)
    #expect(resolvedLeftContextLengthLimit([
        "ZEROCON_BENCH_LEFT_CONTEXT_LIMIT": "100",
        "ZEROCON_LEFT_CONTEXT_LIMIT": "80"
    ]) == 100)
    #expect(resolvedLeftContextLengthLimit(["ZEROCON_BENCH_LEFT_CONTEXT_LIMIT": "5"]) == 16)
    #expect(resolvedLeftContextLengthLimit(["ZEROCON_BENCH_LEFT_CONTEXT_LIMIT": "500"]) == 200)
    #expect(resolvedLeftContextLengthLimit(["ZEROCON_BENCH_LEFT_CONTEXT_LIMIT": "invalid"]) == 60)
}

@Test func hybridFeatureFlagsParseEnvironmentModes() {
    let defaults = HybridConversionFeatureFlags.fromEnvironment([:])
    #expect(defaults.enableDirectContinuation)
    #expect(defaults.enableHybridRerank)
    #expect(defaults.enableSessionLexicon)
    #expect(defaults.enableConflictMarginCalibration)
    #expect(defaults.enableSoftAnchor)

    let off = HybridConversionFeatureFlags.fromEnvironment(["ZEROCON_HYBRID_MODE": "off"])
    #expect(!off.enableDirectContinuation)
    #expect(!off.enableHybridRerank)
    #expect(!off.enableSessionLexicon)
    #expect(!off.enableConflictMarginCalibration)
    #expect(!off.enableSoftAnchor)

    let phase1 = HybridConversionFeatureFlags.fromEnvironment(["ZEROCON_HYBRID_MODE": "phase1"])
    #expect(phase1.enableDirectContinuation)
    #expect(!phase1.enableHybridRerank)
    #expect(!phase1.enableSessionLexicon)
    #expect(!phase1.enableConflictMarginCalibration)
    #expect(!phase1.enableSoftAnchor)

    let phase1Cal = HybridConversionFeatureFlags.fromEnvironment(["ZEROCON_HYBRID_MODE": "phase1_cal"])
    #expect(phase1Cal.enableDirectContinuation)
    #expect(!phase1Cal.enableHybridRerank)
    #expect(phase1Cal.enableConflictMarginCalibration)
    #expect(!phase1Cal.enableSoftAnchor)

    let noSoft = HybridConversionFeatureFlags.fromEnvironment(["ZEROCON_HYBRID_MODE": "no_soft_anchor"])
    #expect(noSoft.enableDirectContinuation)
    #expect(noSoft.enableHybridRerank)
    #expect(noSoft.enableSessionLexicon)
    #expect(noSoft.enableConflictMarginCalibration)
    #expect(!noSoft.enableSoftAnchor)
}

@Test func sessionLexiconExtractsLongRangeProperNounsAndSkipsStopWords() {
    let farContext = "北宋の学者である沈括は夢渓筆談を著し、沈は1072年に場合や現在は除かれる。ZeroConvertとアルゴリズムとシッポちゃんも記録された。"
    let filler = String(repeating: "あ", count: 48)
    let nearContext = "最近の天文観測について述べる。"
    let lexicon = extractSessionLexicon(from: farContext + filler + nearContext)

    #expect(lexicon["沈括"] == 3.2)
    #expect(lexicon["沈"] == 4.4)
    #expect(lexicon["夢渓筆談"] == 3.2)
    #expect(lexicon["ZeroConvert"] == 1.8)
    #expect(lexicon["アルゴリズム"] == 3.4)
    #expect(lexicon["シッポ"] == 3.4)
    #expect(lexicon["天文観測"] == 2.2)
    #expect(lexicon["場合"] == nil)
    #expect(lexicon["現在"] == nil)
}

@Test func calibrateAutoCommitMarginsHoldsOovHomophoneAndKanaRuns() {
    // Example surface: "車載が未登録ひらがな"
    let s1 = "車載"
    let s2 = "が"
    let s3 = "未登録"
    let s4 = "ひら"
    let s5 = "が"
    let s6 = "な"
    let full = s1 + s2 + s3 + s4 + s5 + s6

    let b1 = s1.utf8.count
    let b2 = b1 + s2.utf8.count
    let b3 = b2 + s3.utf8.count
    let b4 = b3 + s4.utf8.count
    let b5 = b4 + s5.utf8.count
    let b6 = b5 + s6.utf8.count

    let rawMargins = [
        TokenLogitMargin(byteEnd: b1, marginMilli: 3000),
        TokenLogitMargin(byteEnd: b2, marginMilli: 3200),
        TokenLogitMargin(byteEnd: b3, marginMilli: 2800),
        TokenLogitMargin(byteEnd: b4, marginMilli: 2600),
        TokenLogitMargin(byteEnd: b5, marginMilli: 2600),
        TokenLogitMargin(byteEnd: b6, marginMilli: 2600),
    ]
    let spans = [
        DirectAlignedSpan(
            r1: 0, r2: 4, s1: 0, s2: 2, byteStart: 0, byteEnd: b1,
            surface: s1, ruby: "シャサイ",
            isFromDictionary: true, isKanaLiteral: false, hasStrongDictHomophone: true
        ),
        DirectAlignedSpan(
            r1: 4, r2: 5, s1: 2, s2: 3, byteStart: b1, byteEnd: b2,
            surface: s2, ruby: "ガ",
            isFromDictionary: true, isKanaLiteral: false, hasStrongDictHomophone: false
        ),
        DirectAlignedSpan(
            r1: 5, r2: 9, s1: 3, s2: 6, byteStart: b2, byteEnd: b3,
            surface: s3, ruby: "ミトウロク",
            isFromDictionary: false, isKanaLiteral: false, hasStrongDictHomophone: false
        ),
        DirectAlignedSpan(
            r1: 9, r2: 11, s1: 6, s2: 8, byteStart: b3, byteEnd: b4,
            surface: s4, ruby: "ヒラ",
            isFromDictionary: false, isKanaLiteral: true, hasStrongDictHomophone: false
        ),
        DirectAlignedSpan(
            r1: 11, r2: 12, s1: 8, s2: 9, byteStart: b4, byteEnd: b5,
            surface: s5, ruby: "ガ",
            isFromDictionary: false, isKanaLiteral: true, hasStrongDictHomophone: false
        ),
        DirectAlignedSpan(
            r1: 12, r2: 13, s1: 9, s2: 10, byteStart: b5, byteEnd: b6,
            surface: s6, ruby: "ナ",
            isFromDictionary: false, isKanaLiteral: true, hasStrongDictHomophone: false
        ),
    ]

    // With totalReadingCount = 12 (remaining after s1 = 8 < 9), homophone s1 is held (< 1200).
    let held = calibrateAutoCommitMargins(
        margins: rawMargins,
        alignedSpans: spans,
        totalReadingCount: 12,
        previewText: full
    )
    #expect(held[0].marginMilli == 1100)
    #expect(held[1].marginMilli == 3200)
    #expect(held[2].marginMilli == 600)
    #expect(held[3].marginMilli == 1100)
    #expect(held[4].marginMilli == 1100)
    #expect(held[5].marginMilli == 1100)

    // With sufficient right context (totalReadingCount = 15, remaining = 11 >= 9), s1 is released.
    let released = calibrateAutoCommitMargins(
        margins: rawMargins,
        alignedSpans: spans,
        totalReadingCount: 15,
        previewText: full
    )
    #expect(released[0].marginMilli == 3000)

    // With a sentence end after s1, s1 is also released even with short remaining reading.
    let sentenceEnded = calibrateAutoCommitMargins(
        margins: [TokenLogitMargin(byteEnd: b1, marginMilli: 3000)],
        alignedSpans: [spans[0]],
        totalReadingCount: 6,
        previewText: "車載です。"
    )
    #expect(sentenceEnded[0].marginMilli == 3000)
}

@Test func dynamicZenzaiInferenceLimitScalesWithReadingLength() {
    #expect(dynamicZenzaiInferenceLimit(forReadingLength: 0) == 5)
    #expect(dynamicZenzaiInferenceLimit(forReadingLength: 10) == 5)
    #expect(dynamicZenzaiInferenceLimit(forReadingLength: 30) == 5)
    #expect(dynamicZenzaiInferenceLimit(forReadingLength: 42) == 7)
    #expect(dynamicZenzaiInferenceLimit(forReadingLength: 72) == 12)
    #expect(dynamicZenzaiInferenceLimit(forReadingLength: 150) == 20)
}

@Test func softAnchorWindowPromotesStableHighConfidencePrefixAndCombinesCandidates() throws {
    let state = SoftAnchorWindowState()
    let prefixReading = "きょうのてんきははれで、"
    let prefixSurface = "今日の天気は晴れで、"
    let prefixElements = [
        makeTestElement(word: "今日の天気は晴れで、", ruby: "キョウノテンキハハレデ、")
    ]
    let prefixMargins = [
        TokenLogitMargin(byteEnd: prefixSurface.utf8.count, marginMilli: 2600)
    ]

    state.recordObservation(
        reading: prefixReading,
        surface: prefixSurface,
        elements: prefixElements,
        calibratedMargins: prefixMargins
    )
    // Too short to activate (< 34 chars).
    #expect(state.resolveAnchor(for: prefixReading + "あしたも") == nil)

    // Two stable observations extending the prefix past the boundary.
    let midReading = prefixReading + "あしたもいいてんきが"
    let midSurface = prefixSurface + "明日も良い天気が"
    state.recordObservation(
        reading: midReading,
        surface: midSurface,
        elements: prefixElements + [makeTestElement(word: "明日も良い天気が", ruby: "アシタモイイテンキガ")],
        calibratedMargins: [TokenLogitMargin(byteEnd: midSurface.utf8.count, marginMilli: 2500)]
    )
    let longReading = midReading + "つづくよていとなっています"
    let longSurface = midSurface + "続く予定となっています"
    state.recordObservation(
        reading: longReading,
        surface: longSurface,
        elements: prefixElements + [makeTestElement(word: "明日も良い天気が続く予定となっています", ruby: "アシタモイイテンキガツヅクヨテイトナッテイマス")],
        calibratedMargins: [TokenLogitMargin(byteEnd: longSurface.utf8.count, marginMilli: 2500)]
    )

    let extendedReading = longReading + "のでごあんしんください"
    #expect(extendedReading.count >= 34)
    let anchor = try #require(state.resolveAnchor(for: extendedReading))
    #expect(anchor.surface == prefixSurface || anchor.surface == midSurface)

    let tailCandidate = Candidate(
        text: "ご安心ください",
        value: -3.0,
        composingCount: .surfaceCount(7),
        lastMid: MIDData.一般.mid,
        data: [makeTestElement(word: "ご安心ください", ruby: "ゴアンシンクダサイ")]
    )
    let combined = prependSoftAnchor(anchor, to: tailCandidate, fullReadingCount: extendedReading.count)
    #expect(combined.text == anchor.surface + "ご安心ください")
    #expect(combined.composingCount == .surfaceCount(extendedReading.count))
    #expect(combined.data.count == anchor.elements.count + 1)

    let tailMargins = [TokenLogitMargin(byteEnd: "ご安心ください".utf8.count, marginMilli: 2100)]
    let combinedMargins = combineSoftAnchorMargins(anchor: anchor, tailMargins: tailMargins)
    #expect(combinedMargins.count == 2)
    #expect(combinedMargins[0].byteEnd == anchor.surface.utf8.count)
    #expect(combinedMargins[1].byteEnd == combined.text.utf8.count)
    #expect(combinedMargins[1].marginMilli == 2100)

    // Deleting back before anchor invalidates it.
    #expect(state.resolveAnchor(for: "きょう") == nil)
    #expect(state.activeAnchor == nil)
}

@Test func directContinuationWithForcedPrefixProducesMarginsWithoutSlicing() throws {
    let repoRoot = URL(filePath: #filePath)
        .deletingLastPathComponent()
        .deletingLastPathComponent()
        .deletingLastPathComponent()
        .deletingLastPathComponent()
        .deletingLastPathComponent()
    let dictionary = repoRoot.appendingPathComponent("ZeroConvertIME-windows/Dictionary", isDirectory: true)
    let model = repoRoot.appendingPathComponent("artifacts/models/zerocon/zerocon-nano-v4.5-iq4nl-emb8.gguf")
    let emoji = dictionary.appendingPathComponent("emoji_all_E15.1.txt")
    guard FileManager.default.fileExists(atPath: dictionary.appendingPathComponent("louds/charID.chid").path),
          FileManager.default.fileExists(atPath: model.path) else {
        return
    }

    let store = DicdataStore(dictionaryURL: dictionary, preloadDictionary: false)
    let main = KanaKanjiConverter(dicdataStore: store)
    let supplement = KanaKanjiConverter(dicdataStore: store)

    var previewInput = ComposingText()
    previewInput.insertAtCursorPosition("じょうほうをえたり", inputStyle: .direct)
    var combinedInput = ComposingText()
    combinedInput.insertAtCursorPosition("ついかじょうほうをえたり", inputStyle: .direct)

    let baseOptions = makeConvertRequestOptions(
        context: "",
        zenzaiEnabled: true,
        runtimeDirectoryURL: dictionary,
        emojiDictionaryURL: emoji,
        zenzaiWeightURL: model,
        profile: "",
        learningType: .nothing,
        experimentalKeyboardTypoCorrection: false
    )
    let execution = executeZenzaiWithNormalNBestSupplement(
        mainConverter: main,
        supplementConverter: supplement,
        inputData: previewInput,
        promptInputData: combinedInput,
        forcedPrefixSurface: "追加",
        zenzaiOptions: optionsForZenzaiConversion(from: baseOptions, readingLength: combinedInput.convertTarget.count),
        supplementOptions: optionsForNormalNBestSupplement(from: baseOptions),
        rawFullContext: "追加",
        featureFlags: HybridConversionFeatureFlags(),
        emitLogs: false,
        operation: "test_direct_continuation",
        diagnosticDetails: ""
    )

    #expect(execution.usedDirectModelFirst)
    #expect(!execution.topTokenMargins.isEmpty)
    let topText = try #require(execution.zenzai.mainResults.first?.text)
    #expect(!topText.hasPrefix("追加"))
    #expect(topText.contains("情報"))
}
