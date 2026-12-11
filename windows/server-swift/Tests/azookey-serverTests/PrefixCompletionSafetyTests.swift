import Foundation
import KanaKanjiConverterModule
import Testing
@testable import azookey_server

private func prefixCompletionTestRootURL() -> URL {
    URL(filePath: #filePath)
        .deletingLastPathComponent()
        .deletingLastPathComponent()
        .deletingLastPathComponent()
}

private func makeRomajiComposingText(_ ascii: String) -> ComposingText {
    var composing = ComposingText()
    composing.insertAtCursorPosition(ascii, inputStyle: .roman2kana)
    return composing
}

private func makePrefixTestOptions(packageRoot: URL, memoryURL: URL) -> ConvertRequestOptions {
    ConvertRequestOptions(
        requireJapanesePrediction: .disabled,
        requireEnglishPrediction: .disabled,
        keyboardLanguage: .ja_JP,
        learningType: .nothing,
        memoryDirectoryURL: memoryURL,
        sharedContainerURL: memoryURL,
        textReplacer: .init {
            packageRoot.appending(path: "azooKey_emoji_dictionary_storage/EmojiDictionary/emoji_all_E15.1.txt")
        },
        specialCandidateProviders: nil,
        zenzaiMode: .off,
        metadata: nil
    )
}

@Suite(.serialized)
struct PrefixCompletionSafetyTests {
    @Test
    @MainActor
    func romajiSuffixMismatchAfterCommitDoesNotReuseStaleLatticeOrCrash() throws {
        let packageRoot = prefixCompletionTestRootURL()
        let dictionaryURL = packageRoot.appending(path: "azooKey_dictionary_storage/Dictionary")
        let memoryURL = FileManager.default.temporaryDirectory
            .appending(path: "zeroconvert-prefix-safety-\(UUID().uuidString)", directoryHint: .isDirectory)
        try FileManager.default.createDirectory(at: memoryURL, withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: memoryURL) }

        let options = makePrefixTestOptions(packageRoot: packageRoot, memoryURL: memoryURL)
        let localConverter = KanaKanjiConverter(dictionaryURL: dictionaryURL, preloadDictionary: false)

        // 1. Convert "あした" (romaji: a,s,h,i,t,a), then mark completed without stopComposition().
        let ashita = makeRomajiComposingText("ashita")
        let ashitaResult = localConverter.requestCandidates(ashita, options: options)
        let committed = try #require(ashitaResult.mainResults.first)
        localConverter.setCompletedData(committed)

        // 2. Start a brand new word with "a" ("あ"): input suffix matches [a] inside "ashita",
        //    but convertTarget "あした" does not end with "あ". Must not crash or return "た".
        let aInput = makeRomajiComposingText("a")
        let aResult = localConverter.requestCandidates(aInput, options: options)
        #expect(!aResult.mainResults.isEmpty)
        #expect(aResult.mainResults.contains(where: { $0.text == "あ" || $0.text == "ア" }))

        // 3. Same mismatch across multi-char romaji: "かき" ([k,a,k,i]) -> "あき" ([a,k,i]).
        let kaki = makeRomajiComposingText("kaki")
        let kakiResult = localConverter.requestCandidates(kaki, options: options)
        let kakiCommitted = try #require(kakiResult.mainResults.first)
        localConverter.setCompletedData(kakiCommitted)

        let aki = makeRomajiComposingText("aki")
        let akiResult = localConverter.requestCandidates(aki, options: options)
        #expect(!akiResult.mainResults.isEmpty)
        #expect(akiResult.mainResults.contains(where: { $0.text == "秋" || $0.text == "あき" }))
    }

    @Test
    @MainActor
    func directZenzaiAbortFollowedByCommitAndRomajiSuffixDoesNotCrash() throws {
        let packageRoot = prefixCompletionTestRootURL()
        let dictionaryURL = packageRoot.appending(path: "azooKey_dictionary_storage/Dictionary")
        let memoryURL = FileManager.default.temporaryDirectory
            .appending(path: "zeroconvert-direct-abort-\(UUID().uuidString)", directoryHint: .isDirectory)
        try FileManager.default.createDirectory(at: memoryURL, withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: memoryURL) }

        let options = makePrefixTestOptions(packageRoot: packageRoot, memoryURL: memoryURL)
        let localConverter = KanaKanjiConverter(dictionaryURL: dictionaryURL, preloadDictionary: false)

        // Seed an earlier 1-char lattice ("あ"), then finalize a longer Direct Zenzai decodeAborted
        // for "あした" (surface count 3) and commit. Previously this left previousInputData="あした"
        // paired with a stale 1-char lattice, trapping with Index out of range in afterComplete.
        let initial = makeRomajiComposingText("a")
        let initialResult = localConverter.requestCandidates(initial, options: options)
        let committed = try #require(initialResult.mainResults.first)

        let longer = makeRomajiComposingText("ashita")
        _ = localConverter.finalizeDirectZenzaiResultHybrid(
            .decodeAborted,
            inputData: longer,
            options: options,
            normalNBestResults: [],
            reusableLattice: nil
        )
        localConverter.setCompletedData(committed)

        let suffix = makeRomajiComposingText("shita")
        let suffixResult = localConverter.requestCandidates(suffix, options: options)
        #expect(!suffixResult.mainResults.isEmpty)
        #expect(suffixResult.mainResults.contains(where: { $0.text == "下" || $0.text == "した" }))
    }

    @Test
    @MainActor
    func validPartialCommitPrefixCompletionStillSucceeds() throws {
        let packageRoot = prefixCompletionTestRootURL()
        let dictionaryURL = packageRoot.appending(path: "azooKey_dictionary_storage/Dictionary")
        let memoryURL = FileManager.default.temporaryDirectory
            .appending(path: "zeroconvert-valid-partial-\(UUID().uuidString)", directoryHint: .isDirectory)
        try FileManager.default.createDirectory(at: memoryURL, withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: memoryURL) }

        let options = makePrefixTestOptions(packageRoot: packageRoot, memoryURL: memoryURL)
        let localConverter = KanaKanjiConverter(dictionaryURL: dictionaryURL, preloadDictionary: false)

        let full = makeRomajiComposingText("ashita")
        let fullResult = localConverter.requestCandidates(full, options: options)
        let firstClause = try #require(fullResult.firstClauseResults.first ?? fullResult.mainResults.first)
        localConverter.setCompletedData(firstClause)

        // Proper suffix on an aligned romaji boundary ("あ" committed, "した" remaining).
        let remaining = makeRomajiComposingText("shita")
        let remainingResult = localConverter.requestCandidates(remaining, options: options)
        #expect(!remainingResult.mainResults.isEmpty)
        #expect(remainingResult.mainResults.contains(where: { $0.text == "下" || $0.text == "した" }))
    }
}
