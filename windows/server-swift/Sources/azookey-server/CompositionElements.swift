import Foundation
import KanaKanjiConverterModule

enum CompositionElementStyle: Int32, Equatable, Sendable {
    case roman2Kana = 0
    case direct = 1
    case frozen = 2

    func toAzooKeyInputStyle(roman2KanaStyle: InputStyle) -> InputStyle {
        switch self {
        case .roman2Kana:
            return roman2KanaStyle
        case .direct:
            return .direct
        case .frozen:
            return .mapped(id: .empty)
        }
    }
}

enum CompositionElementPiece: Equatable, Sendable {
    case text(String)
    case separator
}

struct CompositionElementInput: Equatable, Sendable {
    let piece: CompositionElementPiece
    let style: CompositionElementStyle
}

/// Builds a `ComposingText` snapshot from an ordered element list and optional
/// scalar/character cursor position (`nil` means end of composition).
func buildComposingText(
    from elements: [CompositionElementInput],
    cursorPosition: Int? = nil,
    roman2KanaStyle: InputStyle = currentInputStyle
) -> ComposingText {
    var input: [ComposingText.InputElement] = []
    input.reserveCapacity(elements.count)
    for element in elements {
        let style = element.style.toAzooKeyInputStyle(roman2KanaStyle: roman2KanaStyle)
        switch element.piece {
        case .separator:
            input.append(.init(piece: .compositionSeparator, inputStyle: style))
        case .text(let text):
            for character in text {
                input.append(.init(character: character, inputStyle: style))
            }
        }
    }

    var snapshot = ComposingText()
    if !input.isEmpty {
        snapshot.insertAtCursorPosition(input)
    }

    if let requestedCursor = cursorPosition {
        let readingCount = snapshot.convertTarget.count
        let clampedCursor = max(0, min(requestedCursor, readingCount))
        let delta = clampedCursor - readingCount
        if delta != 0 {
            _ = snapshot.moveCursorFromCursorPosition(count: delta)
        }
    }
    return snapshot
}

/// Convenience overload for hosts (such as Android) whose cursor offset is in UTF-16 code units.
func buildComposingText(
    from elements: [CompositionElementInput],
    cursorUtf16: Int?,
    roman2KanaStyle: InputStyle = currentInputStyle
) -> ComposingText {
    var snapshot = buildComposingText(
        from: elements,
        cursorPosition: nil,
        roman2KanaStyle: roman2KanaStyle
    )
    if let requestedCursorUtf16 = cursorUtf16 {
        let reading = snapshot.convertTarget
        let clampedUtf16 = max(0, min(requestedCursorUtf16, reading.utf16.count))
        let cursorIndex = String.Index(utf16Offset: clampedUtf16, in: reading)
        let cursor = reading.distance(from: reading.startIndex, to: cursorIndex)
        let delta = cursor - reading.count
        if delta != 0 {
            _ = snapshot.moveCursorFromCursorPosition(count: delta)
        }
    }
    return snapshot
}

@_silgen_name("SetCompositionElements")
public func set_composition_elements(
    codepoints: UnsafePointer<UInt32>?,
    isSeparator: UnsafePointer<Bool>?,
    styles: UnsafePointer<Int32>?,
    count: Int32,
    cursorPosition: Int32,
    cursorPtr: UnsafeMutablePointer<CInt>
) -> UnsafeMutablePointer<CChar> {
    discardPinnedLearningCandidatesBeforeCompositionEdit()
    softAnchorWindowState.reset()
    composingTextSnapshots.removeAll()
    converter.stopComposition()
    normalNBestSupplementConverter.stopComposition()

    let elementCount = max(0, Int(count))
    var elements: [CompositionElementInput] = []
    elements.reserveCapacity(elementCount)

    if elementCount > 0,
       let codepoints = codepoints,
       let isSeparator = isSeparator,
       let styles = styles {
        for index in 0..<elementCount {
            let style = CompositionElementStyle(rawValue: styles[index]) ?? .direct
            if isSeparator[index] {
                elements.append(.init(piece: .separator, style: style))
            } else if let scalar = UnicodeScalar(codepoints[index]) {
                elements.append(.init(piece: .text(String(scalar)), style: style))
            }
        }
    }

    let cursorOpt: Int? = cursorPosition < 0 ? nil : Int(cursorPosition)
    composingText = buildComposingText(
        from: elements,
        cursorPosition: cursorOpt,
        roman2KanaStyle: currentInputStyle
    )
    cursorPtr.pointee = CInt(composingText.convertTargetCursorPosition)
    serverLog(
        "DEBUG",
        "SetCompositionElements: completed elements=\(elements.count) cursor=\(cursorPtr.pointee) hiraganaLength=\(composingText.convertTarget.count)"
    )
    return _strdup(composingText.convertTarget)!
}
