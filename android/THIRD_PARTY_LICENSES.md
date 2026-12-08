# Third-Party Open Source Licenses — ZeroCon Keyboard

ZeroCon Keyboard incorporates the following open-source software, dictionaries, and neural network models. We gratefully acknowledge the authors and contributors of these projects.

Full license texts are bundled in the app at `app/src/main/assets/licenses/` (installed as `assets/licenses/*.txt`), together with the notice files referenced below.

The list shown in the settings screen is rendered from `licenses/third-party.json` at the repository root, the same file the Windows settings app uses. Gradle bundles it as `assets/licenses/third-party.json`; do not add a separate hand-written list in the Android UI.

---

## 1. azooKey / AzooKeyKanaKanjiConverter
- **Copyright**: Copyright (c) 2023-2026 Miwa (ensan-hcl) and contributors
- **License**: MIT License
- **Repository**: https://github.com/ensan-hcl/AzooKeyKanaKanjiConverter
- **Notice**: `app/src/main/assets/licenses/NOTICE-MIT.txt`

Permission is hereby granted, free of charge, to any person obtaining a copy of this software and associated documentation files (the "Software"), to deal in the Software without restriction, including without limitation the rights to use, copy, modify, merge, publish, distribute, sublicense, and/or sell copies of the Software, and to permit persons to whom the Software is furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all copies or substantial portions of the Software.

---

## 1b. azooKey-Windows
- **Copyright**: Copyright (c) 2026 fkunn1326 (per the LICENSE file in the Windows source tree; the project is also derived from the batao9/azooKey-Windows fork)
- **License**: MIT License
- **Repository**: https://github.com/fkunn1326/azooKey-Windows
- **Notice**: `app/src/main/assets/licenses/NOTICE-MIT.txt`
- **Usage**: The Android engine is a port of the Windows front end, which is derived from azooKey-Windows. The ported input state machine and romaji table are in `app/src/main/java/com/zeroconvert/ime/azookey/input/`.

Distributed under the same MIT terms reproduced in section 1.

---

## 2. ZeroCon Model Nano / Standard v4.5 / Zenz Neural Kana-Kanji Conversion Models
- **Modifications**: rank-64 DoRA, confidence-gated surgical KL+CE and cross-sentence modern Japanese long-context fine-tuning / SuperDistill from zenz-v3.2-small / zenz-v3.2-xsmall (Apache-2.0 and first-party datasets only), with balanced imatrix quantization and numeral (`nam` digit-masking) refinement.
- **Acquired variants**: `zerocon-nano-v4.5-iq4nl-emb8.gguf` / `zerocon-nano-v4.5-q8_0.gguf` (nano), `zerocon-standard-v4.5-iq4nl-emb8.gguf` / `zerocon-standard-v4.5-q8_0.gguf` (standard; IQ4_NL body with Q8_0 input/output, or Q8_0). Downloaded on demand from the pinned GitHub release and not redistributed with the APK.
- **License of the upstream base used for training**: Apache License 2.0 (`app/src/main/assets/licenses/Apache-2.0.txt`). [Pinned xsmall revision](https://huggingface.co/Miwa-Keita/zenz-v3.2-xsmall-gguf/raw/4f5423f0fad41a73b1242eb96fe5c12ae4fdca83/README.md) · [Pinned small revision](https://huggingface.co/Miwa-Keita/zenz-v3.2-small-gguf/raw/c67e03e07d215c869f591b274c1631170d3e11fe/README.md)
- **ZeroCon modifications**: ZeroCon's terms reserve rights in its own modifications where no separate permission has been granted. Rights already granted under third-party licenses continue to apply.
- **Author**: Miwa Keita (ensan-hcl)
- **URL**: https://huggingface.co/Miwa-Keita/zenz-v3.2-xsmall-gguf
- **License Terms**: http://www.apache.org/licenses/LICENSE-2.0

---

## 3. LOUDS System Dictionary & Emoji Dictionary
- **Authors**: Miwa (ensan-hcl) / azooKey Project (derived from Mozc & Unicode Emoji Annotations)
- **License**: Apache License 2.0
- **License Terms**: http://www.apache.org/licenses/LICENSE-2.0
- **Additional vocabulary**: Selected entries from SudachiDict Full 20260723 (Works Applications Co., Ltd.) were extracted and converted to azooKey's readings, part-of-speech IDs, and scores. The expansion also contains Wikidata structured data (CC0 1.0). The APK carries the Apache License 2.0 text, upstream `LEGAL` (including UniDic and NEologd), and Wikidata attribution under `assets/licenses/AdditionalDictionaryNotices/`. The downloaded dictionary also carries those documents.

---

## 4. llama.cpp
- **Copyright**: Copyright (c) 2023-2026 Georgi Gerganov and contributors
- **License**: MIT License
- **Repository**: https://github.com/ggerganov/llama.cpp
- **Notice**: `app/src/main/assets/licenses/NOTICE-MIT.txt` (permission text)

---

## 5. AndroidX / Jetpack Compose (Apache License 2.0)
- **Copyright**: Copyright (C) The Android Open Source Project
- **License**: Apache License 2.0
- **Components**: `androidx.core:core-ktx`, `androidx.lifecycle:*`, `androidx.activity:activity-compose`, `androidx.savedstate:savedstate-ktx`, and the Compose artifacts pinned by `compose-bom:2024.02.02` (`ui`, `ui-graphics`, `ui-tooling-preview`, `material3`, `material-icons-extended`).
- **Notice**: `app/src/main/assets/licenses/NOTICE-AndroidX-Apache.txt`, license text `app/src/main/assets/licenses/Apache-2.0.txt`
- **Project**: https://androidx.dev/

---

## 6. Kotlin / kotlinx.coroutines (Apache License 2.0)
- **Copyright**: Copyright (C) JetBrains s.r.o. and Kotlin Programming Language contributors
- **License**: Apache License 2.0
- **Components**: Kotlin standard library, `org.jetbrains.kotlinx:kotlinx-coroutines-android`
- **Notice**: `app/src/main/assets/licenses/NOTICE-Kotlin-Apache.txt`
- **Project**: https://kotlinlang.org/ , https://github.com/Kotlin/kotlinx.coroutines

---

## 7. Unicode Data Files (Emoji Test Data)
- **Copyright**: Copyright (c) 1991-2026 Unicode, Inc.
- **License**: Unicode License v3
- **Usage**: `data/emoji/emoji-test-15.1.txt` (Unicode License v3, CLDR order) is the source of `assets/emoji_catalog.tsv`, generated by `node scripts/generate-android-emoji-catalog.mjs`. The same license covers the ICU data bundled in `lib_FoundationICU.so`.
- **Notice**: `app/src/main/assets/licenses/Unicode-License-V3.txt`
- **Terms**: https://www.unicode.org/license.txt

---

## 8. PLaMo 3 Translate (Translation Model)
- Model: pfnet/plamo-3-translate-0.8b / plamo-3-translate-2b (quantized GGUF)
- Author: Preferred Networks, Inc. (PFN), built on PLaMo 3 NICT
- License: PLaMo Community License
- Notice: Free for personal/academic/non-commercial use. Commercial use free for individuals/organizations with annual revenue <= JPY 1 billion (advance registration required). Commercial use above threshold requires separate license agreement with PFN.
- Android download: The Android app does not bundle this model. After the user confirms in the settings screen, it downloads `pfnet/plamo-3-translate-0.8b-GGUF` revision `dbeb0856cb0b004b484f190bb71dd65876297013` (`plamo-3-translate-0.8b-Q4_K_M.gguf`, SHA-256 `923b2f28a9856de1b8b3b610a7e59ded0b14d007466fd5dd526e6a9ecaadafdd`).
- Repository: https://huggingface.co/pfnet/plamo-3-translate-0.8b-GGUF
- License Terms: https://huggingface.co/pfnet/plamo-3-translate-0.8b-GGUF/blob/main/LICENSE/ja

---

## 9. Swift Runtime / Foundation / Dispatch (Apache License 2.0 with Runtime Library Exception)
- **Copyright**: Copyright (c) Apple Inc. and the Swift project authors
- **License**: Apache License 2.0 with Runtime Library Exception
- **Bundled**: `libswiftCore.so`, `libswiftAndroid.so`, `libswiftDispatch.so`, `libswiftObservation.so`, `libswiftSynchronization.so`, `libswift_Builtin_float.so`, `libswift_Concurrency.so`, `libswift_RegexParser.so`, `libswift_StringProcessing.so`, `libswift_math.so`, `libFoundation*.so`, `libdispatch.so`, `libBlocksRuntime.so`
- **Notice**: `app/src/main/assets/licenses/NOTICE-Swift-Runtime.txt`, base license `app/src/main/assets/licenses/Apache-2.0.txt`
- **Repository**: https://github.com/swiftlang/swift

---

## 10. LLVM libc++ (Apache License 2.0 with LLVM Exceptions)
- **Copyright**: Copyright (c) The LLVM Project
- **Bundled**: `libc++_shared.so` (Android NDK C++ standard library)
- **Notice**: `app/src/main/assets/licenses/NOTICE-LLVM.txt`
- **Repository**: https://github.com/llvm/llvm-project

---

## 11. Swift Packages Statically Linked into the Conversion Engine
- **License**: Apache License 2.0 (`app/src/main/assets/licenses/Apache-2.0.txt`)
- **Components**:
  - `swift-algorithms` — https://github.com/apple/swift-algorithms
  - `swift-collections` — https://github.com/apple/swift-collections
  - `swift-numerics` — https://github.com/apple/swift-numerics
  - `swift-transformers` — https://github.com/huggingface/swift-transformers (its tokenizer resources are bundled at `assets/shared-engine/swift-transformers_Hub.resources/`)
  - `swift-tokenizers` — https://github.com/ensan-hcl/swift-tokenizers
  - `Jinja` — https://github.com/johnmai-dev/Jinja, MIT License, Copyright (c) 2024 John Mai
- **Notice**: `app/src/main/assets/licenses/NOTICE-Swift-Runtime.txt`

---

## 12. Mozc-derived Dictionary Data and Keyboard Rewrite Rules (BSD 3-Clause)
- **Copyright**: Copyright 2010-2021, Google Inc.
- **License**: BSD 3-Clause License
- **Usage**: The bundled system dictionary and emoji dictionary are derived, through the azooKey dictionary storage, from Google Mozc dictionary data. The keyboard typo rewrite contract also follows Mozc `converter/key_corrector.cc`.
- **Notice**: `app/src/main/assets/licenses/NOTICE-Mozc.txt`
- **Repository**: https://github.com/google/mozc

---

## 13. cspell-dicts (Bundled English Technical & Proper-Noun Supplement)
- **Copyright**: Copyright (c) Street Side Software
- **License**: MIT License
- **Repository**: https://github.com/streetsidesoftware/cspell-dicts
- **Pinned Revision**: `821ce032b5a8b44b29c9b6afc09280de3e46dba4`
- **Usage**: Selected MIT-licensed technical and company dictionaries (`software-terms`, `companies`, `fullstack`, `aws`, `docker`, `k8s`, `git`, `npm`, `rust`, `swift`, `sql`, `redis`, `css`, `terraform`, `data-science`, `google`, `gaming-terms`, `cryptocurrencies`, `kotlin`) are filtered and bundled with canonical casing in `windows/crates/shared/src/english_supplement.txt` alongside ASCII nouns from SudachiDict Full 20260723 (Apache License 2.0) and ZeroCon's curated list.
- **Notice**: `app/src/main/assets/licenses/NOTICE-MIT.txt`
