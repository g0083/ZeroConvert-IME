#include <android/log.h>
#include <dlfcn.h>
#include <jni.h>
#include <cstdlib>
#include <cstring>
#include <mutex>
#include <string>
#include <vector>
#include "assist_jni.h"
#include "inference_control.h"
#include "keyboard_assist.h"
#include "ggml-backend.h"

extern "C" {
char *zerocon_swift_request(const char *);
void zerocon_swift_free(char *);
void *ZeroConOpenConversionBenchmark(const char *, const char *, int32_t);
void *ZeroConOpenTypoConversionBenchmark(const char *, const char *, bool);
char *ZeroConRunConversionBenchmark(void *, const char *, const char *);
void ZeroConCloseConversionBenchmark(void *);
void ZeroConConfigureRuntimeTuning(int32_t, int32_t, int32_t);
char *ZeroConProbeConversionTuning(void *, const char *);
using Complete = char *(*)(void *, bool, const char *, unsigned long long);
using Release = void (*)(void *, char *);
char *zerocon_assist_request(const char *, Complete, Release, void *);
char *zerocon_assist_policy(const char *);
void zerocon_engine_free(char *);
uint64_t zerocon_composing_new();
uint64_t zerocon_composing_clone(uint64_t);
void zerocon_composing_free(uint64_t);
void zerocon_composing_clear(uint64_t);
void zerocon_composing_restore_from(uint64_t, uint64_t);
char *zerocon_composing_insert_char(uint64_t, uint32_t, int32_t);
char *zerocon_composing_insert_str(uint64_t, const char *, int32_t);
char *zerocon_composing_delete_backward(uint64_t, int32_t);
char *zerocon_composing_delete_forward(uint64_t, int32_t);
int32_t zerocon_composing_move_cursor(uint64_t, int32_t);
int32_t zerocon_composing_set_cursor_utf16(uint64_t, int32_t);
char *zerocon_composing_prefix_complete_utf16(uint64_t, int32_t);
char *zerocon_composing_convert_target(uint64_t);
int32_t zerocon_composing_cursor_utf16(uint64_t);
int32_t zerocon_composing_char_piece_count(uint64_t);
bool zerocon_composing_is_all_direct(uint64_t);
bool zerocon_composing_is_independent_boundary_utf16(uint64_t, int32_t);
char *zerocon_composing_raw_romaji(uint64_t);
char *zerocon_composing_export_swift_elements_json(uint64_t);
uint64_t zerocon_composing_apply_correction(uint64_t, const char *, uint64_t, bool);
void zerocon_composing_snap_free(uint64_t);
bool zerocon_composing_has_intact_prefix(uint64_t, uint64_t);
uint64_t zerocon_composing_build_differential_revert(uint64_t, uint64_t, int32_t *, int32_t *, int32_t *);
bool zerocon_composing_revert_correction(uint64_t, uint64_t, bool);
}

struct CompletionHost {
    JNIEnv *env;
    jobject host;
    jmethodID complete;
    jlong benchmark_inference;
};

extern "C" JNIEXPORT jstring JNICALL
Java_com_zeroconvert_ime_engine_WindowsEngine_nativeAssistPolicy(JNIEnv *env, jobject, jstring input) {
    const auto text = assist_from_java(env, input);
    auto *result = zerocon_assist_policy(text.c_str());
    auto output = assist_to_java(env, result ? result : "{\"error\":\"empty policy response\"}");
    zerocon_engine_free(result);
    return output;
}

extern "C" JNIEXPORT jlong JNICALL
Java_com_zeroconvert_ime_engine_WindowsEngine_nativeConversionEpoch(JNIEnv *, jobject) {
    return static_cast<jlong>(zerocon_conversion_epoch());
}

extern "C" JNIEXPORT void JNICALL
Java_com_zeroconvert_ime_engine_WindowsEngine_nativeAbortConversion(JNIEnv *, jobject) {
    zerocon_conversion_abort();
}

static std::mutex g_env_mutex;

static void safe_set_env(const char *name, const std::string &value) {
    std::lock_guard<std::mutex> lock(g_env_mutex);
    const char *current = getenv(name);
    if (current && value == current) return;
    setenv(name, value.c_str(), 1);
}

static char *complete(void *context, bool prediction, const char *payload, unsigned long long timeout) {
    if (!context || !payload) return nullptr;
    auto *host = static_cast<CompletionHost *>(context);
    // Keyboard repair is scored natively on the loaded model; it never reaches Kotlin.
    if (std::strstr(payload, "\"keyboard_repair\":\"")) {
        if (host->benchmark_inference != 0) {
            return strdup(benchmark_keyboard_repair(host->benchmark_inference, payload, timeout).c_str());
        }
        return strdup(keyboard_assist_request(payload, timeout).c_str());
    }
    auto input = assist_to_java(host->env, payload);
    auto output = static_cast<jstring>(host->env->CallObjectMethod(host->host, host->complete, prediction, input, static_cast<jlong>(timeout)));
    host->env->DeleteLocalRef(input);
    if (host->env->ExceptionCheck() || !output) return nullptr;
    auto text = assist_from_java(host->env, output);
    host->env->DeleteLocalRef(output);
    return strdup(text.c_str());
}

extern "C" JNIEXPORT jstring JNICALL
Java_com_zeroconvert_ime_engine_WindowsEngine_nativeSwift(JNIEnv *env, jobject, jstring input) {
    auto text = assist_from_java(env, input);
    auto *result = zerocon_swift_request(text.c_str());
    auto output = assist_to_java(env, result ? result : "{\"error\":\"empty Swift response\"}");
    zerocon_swift_free(result);
    return output;
}

extern "C" JNIEXPORT void JNICALL
Java_com_zeroconvert_ime_engine_WindowsEngine_nativeSetDataRoot(JNIEnv *env, jobject, jstring input) {
    auto text = assist_from_java(env, input);
    safe_set_env("APPDATA", text);
}

// The Japanese dictionary is downloaded after install, so the engine cannot rely
// on the executable-relative copy. Point Swift at the extracted dictionary.
extern "C" JNIEXPORT void JNICALL
Java_com_zeroconvert_ime_engine_WindowsEngine_nativeSetDictionaryRoot(JNIEnv *env, jobject, jstring input) {
    auto text = assist_from_java(env, input);
    safe_set_env("ZEROCON_DICTIONARY_DIR", text);
}

static std::mutex g_backend_load_mutex;

static bool has_cpu_backend() {
    return ggml_backend_dev_by_type(GGML_BACKEND_DEVICE_TYPE_CPU) != nullptr;
}

static std::string current_shared_lib_dir() {
    Dl_info info{};
    if (dladdr(reinterpret_cast<const void *>(&assist_load_ggml_backends), &info) == 0 || !info.dli_fname) {
        return {};
    }
    std::string path(info.dli_fname);
    const auto slash = path.find_last_of('/');
    if (slash == std::string::npos) return {};
    return path.substr(0, slash + 1);
}

static void *try_dlopen_backend(const std::string &name, const std::string &dl_dir, std::string &resolved_path) {
    if (void *handle = dlopen(name.c_str(), RTLD_NOW | RTLD_LOCAL)) {
        resolved_path = name;
        return handle;
    }
    if (!dl_dir.empty() && name.find('/') == std::string::npos) {
        const std::string full = dl_dir + name;
        if (void *handle = dlopen(full.c_str(), RTLD_NOW | RTLD_LOCAL)) {
            resolved_path = full;
            return handle;
        }
    }
    return nullptr;
}

void assist_load_ggml_backends(const std::string &directory, const std::vector<std::string> &candidates) {
    std::lock_guard<std::mutex> lock(g_backend_load_mutex);
    if (has_cpu_backend()) return;

    // 1. Standard ggml directory scan (works when native libraries are extracted to nativeLibraryDir).
    if (!directory.empty()) {
        ggml_backend_load_all_from_path(directory.c_str());
        if (has_cpu_backend()) {
            __android_log_print(ANDROID_LOG_INFO, "ZeroConBackends",
                                "Loaded ggml CPU backend from nativeLibraryDir: %s", directory.c_str());
            return;
        }
    }

    // 2. Fallback for extractNativeLibs="false" (useLegacyPackaging = false, 16 KB page-size compliant):
    // nativeLibraryDir is empty because .so files stay uncompressed inside base.apk!/lib/<abi>/.
    // Probe candidate libggml-cpu-*.so via dlopen + ggml_backend_score to pick the optimal variant,
    // then load it through ggml_backend_load().
    std::vector<std::string> names = candidates;
    if (names.empty()) {
#if defined(__aarch64__)
        names = {
            "libggml-cpu-android_armv8.0_1.so",
            "libggml-cpu-android_armv8.2_1.so",
            "libggml-cpu-android_armv8.2_2.so",
            "libggml-cpu-android_armv8.6_1.so",
            "libggml-cpu-android_armv9.0_1.so",
            "libggml-cpu-android_armv9.2_1.so",
            "libggml-cpu-android_armv9.2_2.so",
            "libggml-cpu.so",
        };
#else
        names = {"libggml-cpu.so"};
#endif
    }

    const std::string dl_dir = current_shared_lib_dir();
    using ScoreFn = int (*)();
    int best_score = 0;
    std::string best_path;
    bool has_base_candidate = false;

    for (const auto &name : names) {
        if (name == "libggml-cpu.so") {
            has_base_candidate = true;
            continue;
        }
        if (name.rfind("libggml-cpu-", 0) != 0) continue;

        std::string resolved;
        void *handle = try_dlopen_backend(name, dl_dir, resolved);
        if (!handle) {
            __android_log_print(ANDROID_LOG_DEBUG, "ZeroConBackends",
                                "dlopen probe failed for %s: %s", name.c_str(), dlerror());
            continue;
        }
        auto score_fn = reinterpret_cast<ScoreFn>(dlsym(handle, "ggml_backend_score"));
        if (score_fn) {
            const int score = score_fn();
            __android_log_print(ANDROID_LOG_INFO, "ZeroConBackends",
                                "Probed %s -> score=%d", resolved.c_str(), score);
            if (score > best_score) {
                best_score = score;
                best_path = resolved;
            }
        }
        dlclose(handle);
    }

    if (best_score > 0 && !best_path.empty()) {
        ggml_backend_load(best_path.c_str());
    }
    if (!has_cpu_backend() && (has_base_candidate || best_score == 0)) {
        ggml_backend_load("libggml-cpu.so");
        if (!has_cpu_backend() && !dl_dir.empty()) {
            const std::string full = dl_dir + "libggml-cpu.so";
            ggml_backend_load(full.c_str());
        }
    }

    if (has_cpu_backend()) {
        __android_log_print(ANDROID_LOG_INFO, "ZeroConBackends",
                            "Loaded ggml CPU backend via dlopen fallback: %s (score=%d)",
                            best_path.empty() ? "libggml-cpu.so" : best_path.c_str(), best_score);
    } else {
        __android_log_print(ANDROID_LOG_ERROR, "ZeroConBackends",
                            "Failed to load any ggml CPU backend (dir=%s, dl_dir=%s, candidates=%zu)",
                            directory.c_str(), dl_dir.c_str(), names.size());
    }
}

extern "C" JNIEXPORT void JNICALL
Java_com_zeroconvert_ime_engine_WindowsEngine_nativeLoadBackends(
        JNIEnv *env, jobject, jstring input, jobjectArray candidates_array) {
    const auto directory = assist_from_java(env, input);
    std::vector<std::string> candidates;
    if (candidates_array != nullptr) {
        const jsize count = env->GetArrayLength(candidates_array);
        candidates.reserve(static_cast<size_t>(count));
        for (jsize i = 0; i < count; ++i) {
            auto item = static_cast<jstring>(env->GetObjectArrayElement(candidates_array, i));
            if (item != nullptr) {
                auto name = assist_from_java(env, item);
                env->DeleteLocalRef(item);
                if (!name.empty()) candidates.push_back(std::move(name));
            }
        }
    }
    assist_load_ggml_backends(directory, candidates);
}

extern "C" JNIEXPORT void JNICALL
Java_com_zeroconvert_ime_engine_WindowsEngine_nativePreloadAssistDictionary(JNIEnv *env, jobject, jstring path) {
    const auto dictionary_path = assist_from_java(env, path);
    keyboard_assist_preload_dictionary(dictionary_path.c_str());
}

extern "C" JNIEXPORT void JNICALL
Java_com_zeroconvert_ime_engine_WindowsEngine_nativeConfigureAssistThreads(
        JNIEnv *, jobject, jint decode_threads, jint batch_threads) {
    keyboard_assist_configure_threads(decode_threads, batch_threads);
}

static jstring assist_request(JNIEnv *env, jstring input, jobject inference, jlong benchmark_inference = 0) {
    auto cls = env->GetObjectClass(inference);
    auto method = env->GetMethodID(cls, "complete", "(ZLjava/lang/String;J)Ljava/lang/String;");
    env->DeleteLocalRef(cls);
    if (!method) return nullptr;
    CompletionHost host{env, inference, method, benchmark_inference};
    auto text = assist_from_java(env, input);
    auto *result = zerocon_assist_request(text.c_str(), complete, [](void *, char *value) { free(value); }, &host);
    if (env->ExceptionCheck()) { zerocon_engine_free(result); return nullptr; }
    auto output = assist_to_java(env, result ? result : "null");
    zerocon_engine_free(result);
    return output;
}

extern "C" JNIEXPORT jstring JNICALL
Java_com_zeroconvert_ime_engine_WindowsEngine_nativeAssist(JNIEnv *env, jobject, jstring input, jobject inference) {
    return assist_request(env, input, inference);
}

extern "C" JNIEXPORT jstring JNICALL
Java_com_zeroconvert_ime_benchmark_BenchmarkSession_nativeRun(
        JNIEnv *env, jobject session, jstring input, jlong benchmark_inference) {
    return assist_request(env, input, session, benchmark_inference);
}

extern "C" JNIEXPORT jlong JNICALL
Java_com_zeroconvert_ime_benchmark_BenchmarkSession_nativeOpenCandidates(
        JNIEnv *env, jobject, jstring model, jstring dictionary, jstring library_dir,
        jboolean typo_benchmark, jboolean typo_enabled) {
    const auto directory = assist_from_java(env, library_dir);
    assist_load_ggml_backends(directory);
    const auto model_path = assist_from_java(env, model);
    const auto dictionary_path = assist_from_java(env, dictionary);
    if (typo_benchmark) {
        return reinterpret_cast<jlong>(ZeroConOpenTypoConversionBenchmark(
            model_path.c_str(), dictionary_path.c_str(), typo_enabled != JNI_FALSE));
    }
    return reinterpret_cast<jlong>(ZeroConOpenConversionBenchmark(model_path.c_str(), dictionary_path.c_str(), 0));
}

extern "C" JNIEXPORT jstring JNICALL
Java_com_zeroconvert_ime_benchmark_BenchmarkSession_nativeCandidates(
        JNIEnv *env, jobject, jlong handle, jstring reading, jstring context) {
    const auto input = assist_from_java(env, reading);
    const auto left_context = assist_from_java(env, context);
    auto *result = ZeroConRunConversionBenchmark(reinterpret_cast<void *>(handle), input.c_str(), left_context.c_str());
    auto output = assist_to_java(env, result ? result : "null");
    zerocon_swift_free(result);
    return output;
}

extern "C" JNIEXPORT void JNICALL
Java_com_zeroconvert_ime_benchmark_BenchmarkSession_nativeCloseCandidates(JNIEnv *, jobject, jlong handle) {
    ZeroConCloseConversionBenchmark(reinterpret_cast<void *>(handle));
}

extern "C" JNIEXPORT void JNICALL
Java_com_zeroconvert_ime_benchmark_BenchmarkSession_nativeConfigureCandidates(
        JNIEnv *, jobject, jint decode_threads, jint batch_threads, jint direct_model_first_mode,
        jint typo_decode_threads, jint typo_batch_threads) {
    ZeroConConfigureRuntimeTuning(decode_threads, batch_threads, direct_model_first_mode);
    keyboard_assist_configure_threads(typo_decode_threads, typo_batch_threads);
}

extern "C" JNIEXPORT jstring JNICALL
Java_com_zeroconvert_ime_benchmark_BenchmarkSession_nativeProbeCandidates(
        JNIEnv *env, jobject, jlong handle, jstring configs_json) {
    const auto configs = assist_from_java(env, configs_json);
    auto *result = ZeroConProbeConversionTuning(reinterpret_cast<void *>(handle), configs.c_str());
    auto output = assist_to_java(env, result ? result : "null");
    zerocon_swift_free(result);
    return output;
}

// =============================================================================
// Primitive Handle JNI for Unified Rust ComposingBuffer
// =============================================================================

static jstring take_engine_string(JNIEnv *env, char *raw) {
    auto out = assist_to_java(env, raw ? raw : "");
    zerocon_engine_free(raw);
    return out;
}

extern "C" JNIEXPORT jlong JNICALL
Java_com_zeroconvert_ime_engine_NativeComposingBuffer_nativeNew(JNIEnv *, jclass) {
    return static_cast<jlong>(zerocon_composing_new());
}

extern "C" JNIEXPORT jlong JNICALL
Java_com_zeroconvert_ime_engine_NativeComposingBuffer_nativeClone(JNIEnv *, jclass, jlong handle) {
    return static_cast<jlong>(zerocon_composing_clone(static_cast<uint64_t>(handle)));
}

extern "C" JNIEXPORT void JNICALL
Java_com_zeroconvert_ime_engine_NativeComposingBuffer_nativeFree(JNIEnv *, jclass, jlong handle) {
    zerocon_composing_free(static_cast<uint64_t>(handle));
}

extern "C" JNIEXPORT void JNICALL
Java_com_zeroconvert_ime_engine_NativeComposingBuffer_nativeClear(JNIEnv *, jclass, jlong handle) {
    zerocon_composing_clear(static_cast<uint64_t>(handle));
}

extern "C" JNIEXPORT void JNICALL
Java_com_zeroconvert_ime_engine_NativeComposingBuffer_nativeRestoreFrom(JNIEnv *, jclass, jlong dst, jlong src) {
    zerocon_composing_restore_from(static_cast<uint64_t>(dst), static_cast<uint64_t>(src));
}

extern "C" JNIEXPORT jstring JNICALL
Java_com_zeroconvert_ime_engine_NativeComposingBuffer_nativeInsertChar(
    JNIEnv *env, jclass, jlong handle, jint codepoint, jint style
) {
    return take_engine_string(
        env,
        zerocon_composing_insert_char(static_cast<uint64_t>(handle), static_cast<uint32_t>(codepoint), style)
    );
}

extern "C" JNIEXPORT jstring JNICALL
Java_com_zeroconvert_ime_engine_NativeComposingBuffer_nativeInsertStr(
    JNIEnv *env, jclass, jlong handle, jstring text, jint style
) {
    const auto utf8 = assist_from_java(env, text);
    return take_engine_string(
        env,
        zerocon_composing_insert_str(static_cast<uint64_t>(handle), utf8.c_str(), style)
    );
}

extern "C" JNIEXPORT jstring JNICALL
Java_com_zeroconvert_ime_engine_NativeComposingBuffer_nativeDeleteBackward(
    JNIEnv *env, jclass, jlong handle, jint count
) {
    return take_engine_string(
        env,
        zerocon_composing_delete_backward(static_cast<uint64_t>(handle), count)
    );
}

extern "C" JNIEXPORT jstring JNICALL
Java_com_zeroconvert_ime_engine_NativeComposingBuffer_nativeDeleteForward(
    JNIEnv *env, jclass, jlong handle, jint count
) {
    return take_engine_string(
        env,
        zerocon_composing_delete_forward(static_cast<uint64_t>(handle), count)
    );
}

extern "C" JNIEXPORT jint JNICALL
Java_com_zeroconvert_ime_engine_NativeComposingBuffer_nativeMoveCursor(
    JNIEnv *, jclass, jlong handle, jint delta
) {
    return static_cast<jint>(zerocon_composing_move_cursor(static_cast<uint64_t>(handle), delta));
}

extern "C" JNIEXPORT jint JNICALL
Java_com_zeroconvert_ime_engine_NativeComposingBuffer_nativeSetCursorUtf16(
    JNIEnv *, jclass, jlong handle, jint utf16Offset
) {
    return static_cast<jint>(zerocon_composing_set_cursor_utf16(static_cast<uint64_t>(handle), utf16Offset));
}

extern "C" JNIEXPORT jstring JNICALL
Java_com_zeroconvert_ime_engine_NativeComposingBuffer_nativePrefixCompleteUtf16(
    JNIEnv *env, jclass, jlong handle, jint utf16Count
) {
    return take_engine_string(
        env,
        zerocon_composing_prefix_complete_utf16(static_cast<uint64_t>(handle), utf16Count)
    );
}

extern "C" JNIEXPORT jstring JNICALL
Java_com_zeroconvert_ime_engine_NativeComposingBuffer_nativeConvertTarget(
    JNIEnv *env, jclass, jlong handle
) {
    return take_engine_string(env, zerocon_composing_convert_target(static_cast<uint64_t>(handle)));
}

extern "C" JNIEXPORT jint JNICALL
Java_com_zeroconvert_ime_engine_NativeComposingBuffer_nativeCursorUtf16(JNIEnv *, jclass, jlong handle) {
    return static_cast<jint>(zerocon_composing_cursor_utf16(static_cast<uint64_t>(handle)));
}

extern "C" JNIEXPORT jint JNICALL
Java_com_zeroconvert_ime_engine_NativeComposingBuffer_nativeCharPieceCount(JNIEnv *, jclass, jlong handle) {
    return static_cast<jint>(zerocon_composing_char_piece_count(static_cast<uint64_t>(handle)));
}

extern "C" JNIEXPORT jboolean JNICALL
Java_com_zeroconvert_ime_engine_NativeComposingBuffer_nativeIsAllDirect(JNIEnv *, jclass, jlong handle) {
    return zerocon_composing_is_all_direct(static_cast<uint64_t>(handle)) ? JNI_TRUE : JNI_FALSE;
}

extern "C" JNIEXPORT jboolean JNICALL
Java_com_zeroconvert_ime_engine_NativeComposingBuffer_nativeIsIndependentBoundaryUtf16(
    JNIEnv *, jclass, jlong handle, jint utf16Offset
) {
    return zerocon_composing_is_independent_boundary_utf16(static_cast<uint64_t>(handle), utf16Offset)
        ? JNI_TRUE : JNI_FALSE;
}

extern "C" JNIEXPORT jstring JNICALL
Java_com_zeroconvert_ime_engine_NativeComposingBuffer_nativeRawRomaji(JNIEnv *env, jclass, jlong handle) {
    char *raw = zerocon_composing_raw_romaji(static_cast<uint64_t>(handle));
    if (!raw) return nullptr;
    auto out = assist_to_java(env, raw);
    zerocon_engine_free(raw);
    return out;
}

extern "C" JNIEXPORT jstring JNICALL
Java_com_zeroconvert_ime_engine_NativeComposingBuffer_nativeExportSwiftElementsJson(
    JNIEnv *env, jclass, jlong handle
) {
    return take_engine_string(
        env,
        zerocon_composing_export_swift_elements_json(static_cast<uint64_t>(handle))
    );
}

extern "C" JNIEXPORT jlong JNICALL
Java_com_zeroconvert_ime_engine_NativeComposingBuffer_nativeApplyCorrection(
    JNIEnv *env, jclass, jlong handle, jstring surface, jlong prevSnap, jboolean isRefinement
) {
    const auto utf8 = assist_from_java(env, surface);
    return static_cast<jlong>(zerocon_composing_apply_correction(
        static_cast<uint64_t>(handle),
        utf8.c_str(),
        static_cast<uint64_t>(prevSnap),
        isRefinement == JNI_TRUE
    ));
}

extern "C" JNIEXPORT void JNICALL
Java_com_zeroconvert_ime_engine_NativeComposingBuffer_nativeSnapFree(JNIEnv *, jclass, jlong snap) {
    zerocon_composing_snap_free(static_cast<uint64_t>(snap));
}

extern "C" JNIEXPORT jboolean JNICALL
Java_com_zeroconvert_ime_engine_NativeComposingBuffer_nativeHasIntactPrefix(
    JNIEnv *, jclass, jlong handle, jlong snap
) {
    return zerocon_composing_has_intact_prefix(static_cast<uint64_t>(handle), static_cast<uint64_t>(snap))
        ? JNI_TRUE : JNI_FALSE;
}

extern "C" JNIEXPORT jlong JNICALL
Java_com_zeroconvert_ime_engine_NativeComposingBuffer_nativeBuildDifferentialRevert(
    JNIEnv *env, jclass, jlong handle, jlong snap, jintArray outCounts
) {
    int32_t orig_chars = 0;
    int32_t applied_chars = 0;
    int32_t trailing_chars = 0;
    uint64_t rev = zerocon_composing_build_differential_revert(
        static_cast<uint64_t>(handle),
        static_cast<uint64_t>(snap),
        &orig_chars,
        &applied_chars,
        &trailing_chars
    );
    if (rev != 0 && outCounts != nullptr && env->GetArrayLength(outCounts) >= 3) {
        jint buf[3] = {orig_chars, applied_chars, trailing_chars};
        env->SetIntArrayRegion(outCounts, 0, 3, buf);
    }
    return static_cast<jlong>(rev);
}

extern "C" JNIEXPORT jboolean JNICALL
Java_com_zeroconvert_ime_engine_NativeComposingBuffer_nativeRevertCorrection(
    JNIEnv *, jclass, jlong handle, jlong snap, jboolean editedAfterApply
) {
    return zerocon_composing_revert_correction(
        static_cast<uint64_t>(handle),
        static_cast<uint64_t>(snap),
        editedAfterApply == JNI_TRUE
    ) ? JNI_TRUE : JNI_FALSE;
}
