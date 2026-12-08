import { useEffect, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { toast } from "sonner";

import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import {
    AlertDialog, AlertDialogAction, AlertDialogCancel, AlertDialogContent,
    AlertDialogDescription, AlertDialogFooter, AlertDialogHeader,
    AlertDialogTitle, AlertDialogTrigger,
} from "@/components/ui/alert-dialog";
import {
    Select, SelectContent, SelectItem, SelectTrigger, SelectValue,
} from "@/components/ui/select";
import { Switch } from "@/components/ui/switch";
import { SettingsRow, SettingsSection } from "@/components/settings-section";
import { DebugSettings } from "@/components/debug-settings";
import { RomajiEditor, normalizeRomajiRows, type RomajiRow } from "@/components/romaji-editor";
import { Zenzai } from "@/pages/zenzai";
import { getConfigAfterPendingUpdates, saveConfigWithToast } from "@/lib/config";
import { downloadTranslationModel, getTranslationModelStatus } from "@/lib/translation-model";

type WidthMode = "half" | "full";
type LearningMode = "enabled" | "read_only" | "disabled";
type LearningScope = "conversion" | "typo" | "english";
type LearningStats = {
    selection_count: number;
    post_composition_bigram_count: number;
    selection_override_count: number;
    typo_count: number;
    english_count: number;
    history_present: boolean;
    history_paused: boolean;
    learning_mode: string;
};
type ToggleKeyBehavior = "latin_mode" | "ime_off";
type ShiftAlphabetBehavior = "direct_uppercase" | "temporary_latin";
type ReconversionKey = "convert" | "shift_convert" | "space" | "win_slash" | "disabled";
type AutoTypoCorrectionStrength = "off" | "conservative" | "standard" | "aggressive";
type AutoCommitLiveConversionMode = "off" | "standard" | "fast";
type ClipboardConfigState = {
    trigger_key: string;
    retention_hours: number;
};
const DEFAULT_CLIPBOARD_CONFIG: ClipboardConfigState = {
    trigger_key: "ctrl_b",
    retention_hours: 1,
};
type GeneralConfigState = {
    punctuation_style: string;
    symbol_style: string;
    space_input: string;
    numpad_input: string;
    punctuation_commit: boolean;
    punctuation_commit_punctuation: boolean;
    punctuation_commit_exclamation: boolean;
    punctuation_commit_question: boolean;
    show_candidate_window_after_space: boolean;
    show_live_conversion_reading: boolean;
    live_conversion_reading_vertical_adjustment: number;
    jev_conversion: boolean;
    predictive_conversion: boolean;
    experimental_typo_correction: boolean;
    english_fallback_correction: boolean;
    auto_typo_correction: AutoTypoCorrectionStrength;
    experimental_ai_assist: boolean;
    experimental_translation: boolean;
    copy_translation_popup: boolean;
    selection_popup_auto_dismiss_secs: number;
    translation_model: string;
    translation_target: string;
    translation_keep_alive: boolean;
    experimental_ai_engine: string;
    auto_commit_live_conversion: AutoCommitLiveConversionMode;
    auto_commit_rewind_on_backspace: boolean;
    follow_input_scope_mode: boolean;
    shift_alphabet_behavior: ShiftAlphabetBehavior;
};
type CharacterWidthGroupsState = Record<
    "alphabet" | "number" | "bracket" | "comma_period" | "middle_dot_corner_bracket" |
    "quote" | "colon_semicolon" | "hash_group" | "tilde" | "math_symbol" | "question_exclamation",
    WidthMode
>;

const DEFAULT_GENERAL_CONFIG: GeneralConfigState = {
    punctuation_style: "touten_kuten",
    symbol_style: "corner_bracket_middle_dot",
    space_input: "always_half",
    numpad_input: "direct_input",
    punctuation_commit: false,
    punctuation_commit_punctuation: true,
    punctuation_commit_exclamation: true,
    punctuation_commit_question: true,
    show_candidate_window_after_space: false,
    show_live_conversion_reading: true,
    live_conversion_reading_vertical_adjustment: 4,
    jev_conversion: false,
    predictive_conversion: false,
    experimental_typo_correction: true,
    english_fallback_correction: true,
    auto_typo_correction: "standard",
    experimental_ai_assist: true,
    experimental_translation: false,
    copy_translation_popup: true,
    selection_popup_auto_dismiss_secs: 4,
    translation_model: "0.8b",
    translation_target: "auto",
    translation_keep_alive: false,
    experimental_ai_engine: "embedded",
    auto_commit_live_conversion: "standard",
    auto_commit_rewind_on_backspace: false,
    follow_input_scope_mode: false,
    shift_alphabet_behavior: "direct_uppercase",
};
const LIVE_CONVERSION_READING_VERTICAL_ADJUSTMENT_MIN = -12;
const LIVE_CONVERSION_READING_VERTICAL_ADJUSTMENT_MAX = 12;
const clampLiveConversionReadingVerticalAdjustment = (value: unknown): number => {
    const number = typeof value === "number" ? value
        : typeof value === "string" ? Number.parseInt(value, 10) : Number.NaN;
    return Number.isFinite(number)
        ? Math.min(LIVE_CONVERSION_READING_VERTICAL_ADJUSTMENT_MAX,
            Math.max(LIVE_CONVERSION_READING_VERTICAL_ADJUSTMENT_MIN, Math.round(number)))
        : DEFAULT_GENERAL_CONFIG.live_conversion_reading_vertical_adjustment;
};
const DEFAULT_WIDTH_GROUPS: CharacterWidthGroupsState = {
    alphabet: "half", number: "half", bracket: "full", comma_period: "full",
    middle_dot_corner_bracket: "full", quote: "full", colon_semicolon: "full",
    hash_group: "half", tilde: "full", math_symbol: "full", question_exclamation: "full",
};
const PUNCTUATION_OPTIONS = [
    { value: "touten_kuten", label: "、。" },
    { value: "fullwidth_comma_fullwidth_period", label: "，．" },
    { value: "touten_fullwidth_period", label: "、．" },
    { value: "fullwidth_comma_kuten", label: "，。" },
];
const SYMBOL_OPTIONS = [
    { value: "corner_bracket_middle_dot", label: "「」・" },
    { value: "square_bracket_backslash", label: "［］／" },
    { value: "corner_bracket_backslash", label: "「」／" },
    { value: "square_bracket_middle_dot", label: "［］・" },
];
const SPACE_OPTIONS = [
    { value: "always_half", label: "常に半角" },
    { value: "follow_input_mode", label: "入力モードに従う" },
];
const NUMPAD_OPTIONS = [
    { value: "direct_input", label: "直接入力" },
    { value: "always_half", label: "常に半角" },
    { value: "follow_input_mode", label: "入力モードに従う" },
];
const TOGGLE_KEY_BEHAVIOR_OPTIONS: { value: ToggleKeyBehavior; label: string }[] = [
    { value: "latin_mode", label: "英数モード切替（英単語補完を使う）" },
    { value: "ime_off", label: "IME オフ（標準 IME 準拠・キー素通し）" },
];
const normalizeToggleKeyBehavior = (value: unknown): ToggleKeyBehavior =>
    TOGGLE_KEY_BEHAVIOR_OPTIONS.some((option) => option.value === value)
        ? value as ToggleKeyBehavior : "latin_mode";
const SHIFT_ALPHABET_BEHAVIOR_OPTIONS: { value: ShiftAlphabetBehavior; label: string }[] = [
    { value: "direct_uppercase", label: "大文字のみ直接入力（Android 準拠・既定）" },
    { value: "temporary_latin", label: "一時英字モードに入る（Shift 単押しで解除）" },
];
const normalizeShiftAlphabetBehavior = (value: unknown): ShiftAlphabetBehavior =>
    SHIFT_ALPHABET_BEHAVIOR_OPTIONS.some((option) => option.value === value)
        ? value as ShiftAlphabetBehavior : "direct_uppercase";
const RECONVERSION_KEY_OPTIONS: { value: ReconversionKey; label: string }[] = [
    { value: "convert", label: "変換" },
    { value: "shift_convert", label: "Shift + 変換" },
    { value: "space", label: "Space" },
    { value: "win_slash", label: "Win + /" },
    { value: "disabled", label: "無効" },
];
const normalizeReconversionKey = (value: unknown): ReconversionKey =>
    RECONVERSION_KEY_OPTIONS.some((option) => option.value === value)
        ? value as ReconversionKey : "win_slash";
const AUTO_TYPO_CORRECTION_OPTIONS: { value: AutoTypoCorrectionStrength; label: string }[] = [
    { value: "off", label: "オフ（提案のみ）" },
    { value: "conservative", label: "ひかえめ（精度重視）" },
    { value: "standard", label: "標準（推奨）" },
    { value: "aggressive", label: "強め（積極的に補正）" },
];
const normalizeAutoTypoCorrectionStrength = (value: unknown): AutoTypoCorrectionStrength => {
    if (value === false) return "off";
    if (value === true) return "standard";
    if (typeof value === "string") {
        const normalized = value.trim().toLowerCase().replace(/-/g, "_");
        if (AUTO_TYPO_CORRECTION_OPTIONS.some((option) => option.value === normalized)) {
            return normalized as AutoTypoCorrectionStrength;
        }
    }
    return "standard";
};
const AUTO_COMMIT_LIVE_CONVERSION_OPTIONS: { value: AutoCommitLiveConversionMode; label: string }[] = [
    { value: "off", label: "オフ" },
    { value: "standard", label: "通常（推奨）" },
    { value: "fast", label: "早め（速度重視）" },
];
const normalizeAutoCommitLiveConversionMode = (value: unknown): AutoCommitLiveConversionMode => {
    if (value === false) return "off";
    if (value === true) return "standard";
    if (typeof value === "string") {
        const normalized = value.trim().toLowerCase().replace(/-/g, "_");
        if (AUTO_COMMIT_LIVE_CONVERSION_OPTIONS.some((option) => option.value === normalized)) {
            return normalized as AutoCommitLiveConversionMode;
        }
        if (["fast", "early", "aggressive", "high", "quick"].includes(normalized)) {
            return "fast";
        }
        if (["off", "disabled", "none", "false"].includes(normalized)) {
            return "off";
        }
    }
    return "standard";
};
const LEARNING_MODE_OPTIONS: { value: LearningMode; label: string }[] = [
    { value: "enabled", label: "学習して履歴を使う" },
    { value: "read_only", label: "既存の履歴のみ使う" },
    { value: "disabled", label: "学習も履歴の使用もしない" },
];
const WIDTH_OPTIONS = [
    { value: "half", label: "半角" },
    { value: "full", label: "全角" },
];
const WIDTH_ROWS: { key: keyof CharacterWidthGroupsState; label: string }[] = [
    { key: "number", label: "数字" },
    { key: "bracket", label: "() {} []" },
    { key: "comma_period", label: "、。" },
    { key: "middle_dot_corner_bracket", label: "･ ｢｣" },
    { key: "quote", label: "\" '" },
    { key: "colon_semicolon", label: ": ;" },
    { key: "hash_group", label: "# % & @ $ ^ _ | ` \\" },
    { key: "tilde", label: "~" },
    { key: "math_symbol", label: "< > = + - / *" },
    { key: "question_exclamation", label: "? !" },
];
const normalizeGeneralConfig = (value?: Record<string, unknown>): GeneralConfigState => {
    const next = { ...DEFAULT_GENERAL_CONFIG };
    for (const key of Object.keys(next) as (keyof GeneralConfigState)[]) {
        if (typeof value?.[key] === typeof next[key]) {
            Object.assign(next, { [key]: value![key] });
        }
    }
    if (next.space_input === "always_full") next.space_input = "follow_input_mode";
    if (!["direct_input", "always_half", "follow_input_mode"].includes(next.numpad_input)) {
        next.numpad_input = DEFAULT_GENERAL_CONFIG.numpad_input;
    }
    next.auto_typo_correction = normalizeAutoTypoCorrectionStrength(value?.auto_typo_correction);
    next.english_fallback_correction =
        typeof value?.english_fallback_correction === "boolean"
            ? value.english_fallback_correction
            : true;
    next.auto_commit_live_conversion = normalizeAutoCommitLiveConversionMode(value?.auto_commit_live_conversion);
    next.live_conversion_reading_vertical_adjustment =
        clampLiveConversionReadingVerticalAdjustment(value?.live_conversion_reading_vertical_adjustment);
    next.shift_alphabet_behavior = normalizeShiftAlphabetBehavior(value?.shift_alphabet_behavior);
    return next;
};
const normalizeLearningMode = (value: unknown): LearningMode =>
    value === "enabled" || value === "read_only" || value === "disabled" ? value : "enabled";
const normalizeWidthGroups = (value?: Record<string, unknown>): CharacterWidthGroupsState => {
    const next = { ...DEFAULT_WIDTH_GROUPS };
    for (const key of Object.keys(next) as (keyof CharacterWidthGroupsState)[]) {
        if (value?.[key] === "half" || value?.[key] === "full") next[key] = value[key];
    }
    return next;
};

export const General = ({ page }: { page: "input" | "conversion" | "keys" | "advanced" }) => {
    const [shortcutValue, setShortcutValue] = useState({
        ctrlSpaceToggle: true, altBackquoteToggle: true, eisuToggle: false,
        toggleKeyBehavior: "latin_mode" as ToggleKeyBehavior,
        initialImeOpen: false,
        reconversionKey: "win_slash" as ReconversionKey,
    });
    const [clipboardValue, setClipboardValue] = useState(DEFAULT_CLIPBOARD_CONFIG);
    const [generalValue, setGeneralValue] = useState(DEFAULT_GENERAL_CONFIG);
    const [widthGroups, setWidthGroups] = useState(DEFAULT_WIDTH_GROUPS);
    const [learningMode, setLearningMode] = useState<LearningMode>("enabled");
    const [learningStats, setLearningStats] = useState<LearningStats | null>(null);
    const [deleteConversionLearning, setDeleteConversionLearning] = useState(true);
    const [deleteTypoLearning, setDeleteTypoLearning] = useState(true);
    const [deleteEnglishLearning, setDeleteEnglishLearning] = useState(true);
    const [romajiRows, setRomajiRows] = useState<RomajiRow[]>([]);
    const [loadState, setLoadState] = useState<"loading" | "ready" | "error">("loading");
    const [loadAttempt, setLoadAttempt] = useState(0);
    const [sandboxText, setSandboxText] = useState("");
    const [translationInstall, setTranslationInstall] = useState<{ modelId: string; sizeBytes: number | null } | null>(null);
    const [translationProgress, setTranslationProgress] = useState<number | null>(null);
    const translationConfirmResolve = useRef<((ok: boolean) => void) | null>(null);
    const liveConversionReadingAdjustmentSaveRef = useRef<{
        saving: boolean; pendingValue: number | null;
    }>({ saving: false, pendingValue: null });

    useEffect(() => {
        let cancelled = false;
        setLoadState("loading");
        getConfigAfterPendingUpdates().then((data) => {
            if (cancelled) return;
            const shortcuts = data.shortcuts ?? {};
            setShortcutValue({
                ctrlSpaceToggle: shortcuts.ctrl_space_toggle ?? true,
                altBackquoteToggle: shortcuts.alt_backquote_toggle ?? true,
                eisuToggle: shortcuts.eisu_toggle ?? false,
                toggleKeyBehavior: normalizeToggleKeyBehavior(shortcuts.toggle_key_behavior),
                initialImeOpen: shortcuts.initial_ime_open ?? false,
                reconversionKey: normalizeReconversionKey(shortcuts.reconversion_key),
            });
            const clipboard = data.clipboard ?? {};
            setClipboardValue({
                trigger_key: clipboard.trigger_key ?? "ctrl_b",
                retention_hours: typeof clipboard.retention_hours === "number" ? clipboard.retention_hours : 1,
            });
            setGeneralValue(normalizeGeneralConfig(data.general));
            setLearningMode(normalizeLearningMode(data.learning?.mode));
            setWidthGroups(normalizeWidthGroups(data.character_width?.groups));
            setRomajiRows(normalizeRomajiRows(data.romaji_table?.rows));
            setLoadState("ready");
            // Counts come from the engine, not the config file, so they load after
            // the settings are ready and never block the page.
            void loadLearningStats();
        }).catch(() => { if (!cancelled) setLoadState("error"); });
        return () => { cancelled = true; };
    }, [page, loadAttempt]);

    const updateGeneralConfig = async <K extends keyof GeneralConfigState>(key: K, nextValue: GeneralConfigState[K]) => {
        const data = await saveConfigWithToast((config) => {
            config.general = config.general ?? {};
            config.general[key] = nextValue;
        });
        if (data) setGeneralValue(normalizeGeneralConfig(data.general));
    };
    const updateClipboardConfig = async <K extends keyof ClipboardConfigState>(key: K, nextValue: ClipboardConfigState[K]) => {
        const data = await saveConfigWithToast((config) => {
            config.clipboard = config.clipboard ?? {};
            config.clipboard[key] = nextValue;
        });
        if (data?.clipboard) {
            setClipboardValue({
                trigger_key: data.clipboard.trigger_key ?? "ctrl_b",
                retention_hours: typeof data.clipboard.retention_hours === "number" ? data.clipboard.retention_hours : 1,
            });
        }
    };
    const updateShortcut = async (key: string, nextValue: boolean | ToggleKeyBehavior | ReconversionKey) => {
        const data = await saveConfigWithToast((config) => {
            config.shortcuts = config.shortcuts ?? {};
            config.shortcuts[key] = nextValue;
        });
        if (data) {
            setShortcutValue({
                ctrlSpaceToggle: data.shortcuts.ctrl_space_toggle,
                altBackquoteToggle: data.shortcuts.alt_backquote_toggle,
                eisuToggle: data.shortcuts.eisu_toggle,
                toggleKeyBehavior: normalizeToggleKeyBehavior(data.shortcuts.toggle_key_behavior),
                initialImeOpen: data.shortcuts.initial_ime_open ?? false,
                reconversionKey: normalizeReconversionKey(data.shortcuts.reconversion_key),
            });
        }
    };
    const updateWidthGroup = async (key: keyof CharacterWidthGroupsState, nextValue: WidthMode) => {
        const data = await saveConfigWithToast((config) => {
            config.character_width = config.character_width ?? {};
            config.character_width.groups = config.character_width.groups ?? {};
            config.character_width.groups[key] = nextValue;
        });
        if (data) setWidthGroups(normalizeWidthGroups(data.character_width?.groups));
    };
    const updateWidthGroupsBatch = async (patch: Partial<CharacterWidthGroupsState>) => {
        const data = await saveConfigWithToast((config) => {
            config.character_width = config.character_width ?? {};
            config.character_width.groups = {
                ...(config.character_width.groups ?? {}),
                ...patch,
            };
        });
        if (data) setWidthGroups(normalizeWidthGroups(data.character_width?.groups));
    };
    const updateLearningMode = async (nextValue: LearningMode) => {
        const data = await saveConfigWithToast((config) => {
            config.learning = config.learning ?? {};
            config.learning.mode = nextValue;
        });
        if (data) setLearningMode(normalizeLearningMode(data.learning?.mode));
    };
    const resetLearningHistory = async (scopes: LearningScope[] = ["conversion"]) => {
        try {
            const result = await invoke<{
                reset: boolean; server_applied: boolean; message?: string | null;
                applied?: string[] | null; failed?: string[] | null;
                stats?: Partial<LearningStats> | null;
            }>("reset_learning_history", { scopes });
            // The engine reports which stores it cleared; a partial reset must not
            // be reported as success just because the call itself succeeded.
            const failed = result.failed ?? [];
            if (result.reset && result.server_applied && failed.length === 0) {
                setLearningStats((previous) => previous && result.stats
                    ? { ...previous, ...result.stats }
                    : previous);
                toast("学習を削除しました");
            } else {
                toast("学習を削除できませんでした", {
                    description: result.message ?? (failed.length > 0 ? `未削除: ${failed.join(", ")}` : undefined),
                });
            }
        } catch (error) {
            toast("学習を削除できませんでした", { description: String(error) });
        }
    };

    const loadLearningStats = async () => {
        try {
            const stats = await invoke<LearningStats>("get_learning_stats");
            setLearningStats(stats);
        } catch {
            // Settings still work without counts; the delete action reports its own errors.
        }
    };

    // 翻訳モデルは配布パッケージに同梱しないため、有効化時にHugging Faceから取得する。
    const ensureTranslationModel = async (modelId: string): Promise<boolean> => {
        let status;
        try {
            status = await getTranslationModelStatus(modelId);
        } catch (error) {
            toast.error(`翻訳モデルの状態を確認できませんでした: ${String(error)}`);
            return false;
        }
        if (status.installed) return true;
        const confirmed = await new Promise<boolean>((resolve) => {
            translationConfirmResolve.current = resolve;
            setTranslationProgress(null);
            setTranslationInstall({ modelId, sizeBytes: status.size_bytes });
        });
        return confirmed;
    };

    const confirmTranslationDownload = async () => {
        const target = translationInstall;
        if (!target) return;
        setTranslationProgress(0);
        try {
            await downloadTranslationModel(target.modelId, setTranslationProgress);
            toast.success("翻訳モデルをダウンロードしました");
            translationConfirmResolve.current?.(true);
        } catch (error) {
            toast.error(`翻訳モデルのダウンロードに失敗しました: ${String(error)}`);
            translationConfirmResolve.current?.(false);
        } finally {
            setTranslationInstall(null);
            setTranslationProgress(null);
            translationConfirmResolve.current = null;
        }
    };

    const cancelTranslationInstall = () => {
        translationConfirmResolve.current?.(false);
        setTranslationInstall(null);
        translationConfirmResolve.current = null;
    };

    const flushLiveConversionReadingVerticalAdjustmentSave = async () => {
        const saveState = liveConversionReadingAdjustmentSaveRef.current;
        if (saveState.saving) return;
        saveState.saving = true;
        try {
            while (saveState.pendingValue !== null) {
                const nextValue = saveState.pendingValue;
                saveState.pendingValue = null;
                const data = await saveConfigWithToast((config) => {
                    config.general = config.general ?? {};
                    config.general.live_conversion_reading_vertical_adjustment = nextValue;
                });
                if (data && saveState.pendingValue === null) setGeneralValue(normalizeGeneralConfig(data.general));
            }
        } finally { saveState.saving = false; }
    };
    const updateLiveConversionReadingVerticalAdjustment = (nextValue: number) => {
        liveConversionReadingAdjustmentSaveRef.current.pendingValue = clampLiveConversionReadingVerticalAdjustment(nextValue);
        void flushLiveConversionReadingVerticalAdjustmentSave();
    };

    if (loadState !== "ready") return (
        <div className="settings-content" role="status">
            <p className={loadState === "error" ? "text-sm text-destructive" : "settings-description"}>
                {loadState === "error" ? "設定を読み込めませんでした。" : "設定を読み込んでいます…"}
            </p>
            {loadState === "error" && <Button variant="outline" onClick={() => setLoadAttempt((attempt) => attempt + 1)}>再試行</Button>}
        </div>
    );

    return (
        <div className="settings-content">
            {page === "input" && <>
                <SettingsSection title="文字の入力">
                    {([
                        ["punctuation_style", "句読点", PUNCTUATION_OPTIONS],
                        ["symbol_style", "記号", SYMBOL_OPTIONS],
                        ["space_input", "スペース", SPACE_OPTIONS],
                        ["numpad_input", "テンキー", NUMPAD_OPTIONS],
                    ] as const).map(([key, label, options]) => (
                        <SettingsRow key={key} label={label} htmlFor={key}>
                            <Select value={generalValue[key]} onValueChange={(value) => void updateGeneralConfig(key, value)}>
                                <SelectTrigger id={key}><SelectValue /></SelectTrigger>
                                <SelectContent>{options.map((option) => <SelectItem key={option.value} value={option.value}>{option.label}</SelectItem>)}</SelectContent>
                            </Select>
                        </SettingsRow>
                    ))}
                </SettingsSection>
                <SettingsSection title="半角・全角">
                    <div className="flex flex-wrap items-center justify-between gap-2 px-3.5 py-2.5">
                        <span className="text-xs text-muted-foreground">一括プリセット</span>
                        <div className="flex flex-wrap gap-1.5">
                            <Button
                                type="button"
                                variant="outline"
                                size="sm"
                                className="h-7 px-2.5 text-xs"
                                onClick={() => void updateWidthGroupsBatch(DEFAULT_WIDTH_GROUPS)}
                            >
                                標準に戻す
                            </Button>
                            <Button
                                type="button"
                                variant="outline"
                                size="sm"
                                className="h-7 px-2.5 text-xs"
                                onClick={() => void updateWidthGroupsBatch({
                                    bracket: "half",
                                    comma_period: "half",
                                    middle_dot_corner_bracket: "half",
                                    quote: "half",
                                    colon_semicolon: "half",
                                    hash_group: "half",
                                    tilde: "half",
                                    math_symbol: "half",
                                    question_exclamation: "half",
                                })}
                            >
                                記号・括弧を半角に統一
                            </Button>
                            <Button
                                type="button"
                                variant="outline"
                                size="sm"
                                className="h-7 px-2.5 text-xs"
                                onClick={() => void updateWidthGroupsBatch({
                                    bracket: "full",
                                    comma_period: "full",
                                    middle_dot_corner_bracket: "full",
                                    quote: "full",
                                    colon_semicolon: "full",
                                    hash_group: "full",
                                    tilde: "full",
                                    math_symbol: "full",
                                    question_exclamation: "full",
                                })}
                            >
                                記号・括弧を全角に統一
                            </Button>
                        </div>
                    </div>
                    {WIDTH_ROWS.map(({ key, label }) => (
                        <SettingsRow key={key} label={label} htmlFor={`width-${key}`}>
                            <Select value={widthGroups[key]} onValueChange={(value: WidthMode) => void updateWidthGroup(key, value)}>
                                <SelectTrigger id={`width-${key}`}><SelectValue /></SelectTrigger>
                                <SelectContent>{WIDTH_OPTIONS.map((option) => <SelectItem key={option.value} value={option.value}>{option.label}</SelectItem>)}</SelectContent>
                            </Select>
                        </SettingsRow>
                    ))}
                </SettingsSection>
                <SettingsSection title="試し打ち（入力テスト）">
                    <div className="space-y-2 px-3.5 py-3">
                        <p className="text-xs text-muted-foreground">設定した句読点・全角半角・ライブ変換の動作をこの場で確認できます。</p>
                        <div className="flex items-center gap-2">
                            <Input
                                value={sandboxText}
                                onChange={(event) => setSandboxText(event.target.value)}
                                placeholder="ここに入力して変換・句読点・全角半角をテスト…"
                                aria-label="試し打ち入力欄"
                            />
                            <Button
                                type="button"
                                variant="outline"
                                size="sm"
                                disabled={!sandboxText}
                                onClick={() => setSandboxText("")}
                            >
                                クリア
                            </Button>
                        </div>
                    </div>
                </SettingsSection>
            </>}
            {page === "conversion" && <>
                <Zenzai />
                <SettingsSection title="確定">
                    <SettingsRow label="長文の自動確定（ストリーミング確定）" description="長い文を入力中、先頭側の変換の確信度と安定性に応じて自動的に確定し、続けて快適に入力できるようにします。" htmlFor="auto-commit-live-conversion">
                        <Select value={generalValue.auto_commit_live_conversion} onValueChange={(value) => void updateGeneralConfig("auto_commit_live_conversion", normalizeAutoCommitLiveConversionMode(value))}>
                            <SelectTrigger id="auto-commit-live-conversion" className="w-64"><SelectValue /></SelectTrigger>
                            <SelectContent>
                                {AUTO_COMMIT_LIVE_CONVERSION_OPTIONS.map((option) => (
                                    <SelectItem key={option.value} value={option.value}>{option.label}</SelectItem>
                                ))}
                            </SelectContent>
                        </Select>
                    </SettingsRow>
                    {generalValue.auto_commit_live_conversion !== "off" && <div className="settings-subgroup">
                        <SettingsRow label="自動確定直後のBackspaceで未確定に戻す" description="自動確定された直後にBackspaceキーを押した際、確定を取り消して未確定の入力状態に戻します。" htmlFor="auto-commit-rewind-on-backspace">
                            <Switch id="auto-commit-rewind-on-backspace" checked={generalValue.auto_commit_rewind_on_backspace} onCheckedChange={(value) => void updateGeneralConfig("auto_commit_rewind_on_backspace", value)} />
                        </SettingsRow>
                    </div>}
                    <SettingsRow label="記号入力で変換を確定" htmlFor="punctuation-commit">
                        <Switch id="punctuation-commit" checked={generalValue.punctuation_commit} onCheckedChange={(value) => void updateGeneralConfig("punctuation_commit", value)} />
                    </SettingsRow>
                    {generalValue.punctuation_commit && <div className="settings-subgroup">
                        {([
                            ["punctuation_commit_punctuation", "句読点"],
                            ["punctuation_commit_exclamation", "！"],
                            ["punctuation_commit_question", "？"],
                        ] as const).map(([key, label]) => (
                            <SettingsRow key={key} label={label} htmlFor={key}>
                                <Switch id={key} checked={generalValue[key]} onCheckedChange={(value) => void updateGeneralConfig(key, value)} />
                            </SettingsRow>
                        ))}
                    </div>}
                </SettingsSection>
                <SettingsSection title="候補と読みの表示">
                    <SettingsRow label="Space / Tab まで候補を非表示" htmlFor="candidate-delay">
                        <Switch id="candidate-delay" checked={generalValue.show_candidate_window_after_space} onCheckedChange={(value) => void updateGeneralConfig("show_candidate_window_after_space", value)} />
                    </SettingsRow>
                    <SettingsRow label="予測変換（単語・フレーズ）" description="入力中の読みをもとに、続きの単語・フレーズを通常候補に表示します。文の続きの提案は「文の先読み」で設定します。" htmlFor="predictive-conversion">
                        <Switch id="predictive-conversion" checked={generalValue.predictive_conversion} onCheckedChange={(value) => void updateGeneralConfig("predictive_conversion", value)} />
                    </SettingsRow>
                    <SettingsRow label="ライブ変換中の読みを表示" htmlFor="live-reading">
                        <Switch id="live-reading" checked={generalValue.show_live_conversion_reading} onCheckedChange={(value) => void updateGeneralConfig("show_live_conversion_reading", value)} />
                    </SettingsRow>
                    {generalValue.show_live_conversion_reading && <div className="settings-subgroup">
                        <SettingsRow label="読み表示の高さ" htmlFor="reading-height">
                            <div className="w-full space-y-1">
                                <div className="flex items-center gap-2 text-xs">
                                    <span>下</span>
                                    <input id="reading-height" type="range" min={LIVE_CONVERSION_READING_VERTICAL_ADJUSTMENT_MIN} max={LIVE_CONVERSION_READING_VERTICAL_ADJUSTMENT_MAX} step={1}
                                        value={generalValue.live_conversion_reading_vertical_adjustment} className="min-w-0 w-full accent-primary"
                                        aria-valuetext={`${generalValue.live_conversion_reading_vertical_adjustment}px`}
                                        onChange={(event) => {
                                            const nextValue = clampLiveConversionReadingVerticalAdjustment(event.currentTarget.value);
                                            setGeneralValue((current) => ({ ...current, live_conversion_reading_vertical_adjustment: nextValue }));
                                        }}
                                        onPointerUp={(event) => updateLiveConversionReadingVerticalAdjustment(event.currentTarget.valueAsNumber)}
                                        onKeyUp={(event) => {
                                            if (["ArrowDown", "ArrowLeft", "ArrowRight", "ArrowUp", "End", "Home", "PageDown", "PageUp"].includes(event.key)) {
                                                updateLiveConversionReadingVerticalAdjustment(event.currentTarget.valueAsNumber);
                                            }
                                        }}
                                        onBlur={(event) => updateLiveConversionReadingVerticalAdjustment(event.currentTarget.valueAsNumber)} />
                                    <span>上</span>
                                </div>
                                <p className="text-right text-xs tabular-nums">{generalValue.live_conversion_reading_vertical_adjustment > 0 ? "+" : ""}{generalValue.live_conversion_reading_vertical_adjustment}px</p>
                            </div>
                        </SettingsRow>
                    </div>}
                </SettingsSection>
                <SettingsSection title="タイポ補正と先読み">
                    <SettingsRow label="タイポ補正" description="打鍵の補正規則とZeroCon Modelで誤入力を補正します。通常変換で補正できなかった入力は、モデルによる補正候補を提案します。補正候補はTabキーで反映できます。" htmlFor="dictionary-typo-correction">
                        <Switch id="dictionary-typo-correction" checked={generalValue.experimental_typo_correction} onCheckedChange={(value) => void updateGeneralConfig("experimental_typo_correction", value)} />
                    </SettingsRow>
                    {generalValue.experimental_typo_correction && (
                        <SettingsRow label="英単語補正" description="日本語モードでそのまま打った英単語や日英混在の入力を英語候補として提案・予測補完します。" htmlFor="english-fallback-correction">
                            <Switch id="english-fallback-correction" checked={generalValue.english_fallback_correction} onCheckedChange={(value) => void updateGeneralConfig("english_fallback_correction", value)} />
                        </SettingsRow>
                    )}
                    {generalValue.experimental_typo_correction && (
                        <SettingsRow label="補正候補を自動で反映" description="確信度の高いタイポ補正や学習済みの補正を自動で読みに反映する強さを選びます。確定前なら打ち進めたあとでもEscキーで補正箇所だけ元に戻せます。" htmlFor="auto-typo-correction">
                            <Select value={generalValue.auto_typo_correction} onValueChange={(value) => void updateGeneralConfig("auto_typo_correction", normalizeAutoTypoCorrectionStrength(value))}>
                                <SelectTrigger id="auto-typo-correction" className="w-64"><SelectValue /></SelectTrigger>
                                <SelectContent>
                                    {AUTO_TYPO_CORRECTION_OPTIONS.map((option) => (
                                        <SelectItem key={option.value} value={option.value}>{option.label}</SelectItem>
                                    ))}
                                </SelectContent>
                            </Select>
                        </SettingsRow>
                    )}
                    <SettingsRow label="文の先読み" description="変換結果と文脈をもとに、ZeroCon Modelが文の続きを提案します。Tabキーで採用・確定します。" htmlFor="ai-assist">
                        <Switch id="ai-assist" checked={generalValue.experimental_ai_assist} onCheckedChange={(value) => void updateGeneralConfig("experimental_ai_assist", value)} />
                    </SettingsRow>
                    {generalValue.experimental_typo_correction && (
                        <SettingsRow label="タイポ補正の推論エンジン" description="通常変換で補正できなかった入力の推論先を選びます。内蔵エンジンでは通常変換と同じZeroCon Modelを使います。LM Studio接続は開発用です。" htmlFor="ai-engine">
                            <Select value={generalValue.experimental_ai_engine || "embedded"} onValueChange={(value) => void updateGeneralConfig("experimental_ai_engine", value)}>
                                <SelectTrigger id="ai-engine" className="w-64"><SelectValue /></SelectTrigger>
                                <SelectContent>
                                    <SelectItem value="embedded">内蔵エンジン（推奨）</SelectItem>
                                    <SelectItem value="lm_studio">LM Studio (検証・デバッグ用)</SelectItem>
                                </SelectContent>
                            </Select>
                        </SettingsRow>
                    )}
                </SettingsSection>
                <SettingsSection title="変換学習">
                    <SettingsRow label="学習と履歴の使用" htmlFor="learning-mode">
                        <Select value={learningMode} onValueChange={(value: LearningMode) => void updateLearningMode(value)}>
                            <SelectTrigger id="learning-mode"><SelectValue /></SelectTrigger>
                            <SelectContent>{LEARNING_MODE_OPTIONS.map((option) => <SelectItem key={option.value} value={option.value}>{option.label}</SelectItem>)}</SelectContent>
                        </Select>
                    </SettingsRow>
                    <SettingsRow
                        label="学習データ"
                        description={learningStats
                            ? `変換学習 ${learningStats.selection_override_count ?? learningStats.selection_count}件 / 文節連鎖 ${learningStats.post_composition_bigram_count ?? 0}件 / 補正学習 ${learningStats.typo_count}件 / 英字学習 ${learningStats.english_count}件${learningStats.history_paused ? "（学習は一時停止中）" : ""}。候補ウィンドウの右クリックからも1件ずつ削除できます。`
                            : "変換学習・補正学習・英字学習の履歴です。候補ウィンドウの右クリックからも1件ずつ削除できます。"}
                    >
                        <AlertDialog>
                            <AlertDialogTrigger asChild><Button variant="outline">学習を削除</Button></AlertDialogTrigger>
                            <AlertDialogContent>
                                <AlertDialogHeader>
                                    <AlertDialogTitle>学習データを削除しますか？</AlertDialogTitle>
                                    <AlertDialogDescription>
                                        選んだ学習を削除します。ユーザー辞書と設定は削除されません。この操作は取り消せません。
                                    </AlertDialogDescription>
                                </AlertDialogHeader>
                                <div className="space-y-3 py-2">
                                    <label className="flex items-start gap-3 text-sm">
                                        <input
                                            type="checkbox"
                                            className="mt-1 size-4"
                                            checked={deleteConversionLearning}
                                            onChange={(event) => setDeleteConversionLearning(event.target.checked)}
                                        />
                                        <span>
                                            <span className="font-medium">変換学習</span>
                                            <span className="block text-muted-foreground">読みと表記の学習（{learningStats?.selection_override_count ?? learningStats?.selection_count ?? 0}件）、文節連鎖（{learningStats?.post_composition_bigram_count ?? 0}件）</span>
                                        </span>
                                    </label>
                                    <label className="flex items-start gap-3 text-sm">
                                        <input
                                            type="checkbox"
                                            className="mt-1 size-4"
                                            checked={deleteTypoLearning}
                                            onChange={(event) => setDeleteTypoLearning(event.target.checked)}
                                        />
                                        <span>
                                            <span className="font-medium">補正学習</span>
                                            <span className="block text-muted-foreground">誤入力の学習履歴（{learningStats?.typo_count ?? 0}件）</span>
                                        </span>
                                    </label>
                                    <label className="flex items-start gap-3 text-sm">
                                        <input
                                            type="checkbox"
                                            className="mt-1 size-4"
                                            checked={deleteEnglishLearning}
                                            onChange={(event) => setDeleteEnglishLearning(event.target.checked)}
                                        />
                                        <span>
                                            <span className="font-medium">英字学習</span>
                                            <span className="block text-muted-foreground">英字モードで入力・選択した単語の学習履歴（{learningStats?.english_count ?? 0}件）</span>
                                        </span>
                                    </label>
                                </div>
                                <AlertDialogFooter>
                                    <AlertDialogCancel>キャンセル</AlertDialogCancel>
                                    <AlertDialogAction
                                        disabled={!deleteConversionLearning && !deleteTypoLearning && !deleteEnglishLearning}
                                        onClick={() => void resetLearningHistory([
                                            ...(deleteConversionLearning ? ["conversion" as LearningScope] : []),
                                            ...(deleteTypoLearning ? ["typo" as LearningScope] : []),
                                            ...(deleteEnglishLearning ? ["english" as LearningScope] : []),
                                        ])}
                                    >削除</AlertDialogAction>
                                </AlertDialogFooter>
                            </AlertDialogContent>
                        </AlertDialog>
                    </SettingsRow>
                </SettingsSection>
            </>}
            {page === "keys" && <>
                <SettingsSection title="クリップボード">
                    <SettingsRow label="起動キー" description="画面上のどこからでもクリップボード履歴を呼び出すショートカットキーを設定します。" htmlFor="clipboard-trigger-key">
                        <Select value={clipboardValue.trigger_key} onValueChange={(value) => void updateClipboardConfig("trigger_key", value)}>
                            <SelectTrigger id="clipboard-trigger-key"><SelectValue /></SelectTrigger>
                            <SelectContent>
                                <SelectItem value="ctrl_b">Ctrl + B (デフォルト)</SelectItem>
                                <SelectItem value="ctrl_shift_v">Ctrl + Shift + V</SelectItem>
                                <SelectItem value="alt_v">Alt + V</SelectItem>
                                <SelectItem value="ctrl_q">Ctrl + Q</SelectItem>
                                <SelectItem value="disabled">無効</SelectItem>
                            </SelectContent>
                        </Select>
                    </SettingsRow>
                    <SettingsRow label="履歴の保持時間" description="未固定のクリップボード履歴を保持する期間です。ピン留めした項目は常に保持されます。" htmlFor="clipboard-retention-hours">
                        <Select value={String(clipboardValue.retention_hours)} onValueChange={(value) => void updateClipboardConfig("retention_hours", Number(value))}>
                            <SelectTrigger id="clipboard-retention-hours"><SelectValue /></SelectTrigger>
                            <SelectContent>
                                <SelectItem value="1">1時間 (デフォルト)</SelectItem>
                                <SelectItem value="3">3時間</SelectItem>
                                <SelectItem value="24">24時間</SelectItem>
                                <SelectItem value="0">無制限 (消去しない)</SelectItem>
                            </SelectContent>
                        </Select>
                    </SettingsRow>
                </SettingsSection>
                <SettingsSection title="英数・かな切り替え">
                    <SettingsRow label="英数切り替え時の動作" description="「英数モード切替」では初回にIMEをオンにし、2回目以降はかな・英数（英単語補完）を切り替えます（無変換キーで完全オフ）。「IME オフ」では毎回IMEのオン・オフを切り替えます。" htmlFor="toggle-key-behavior">
                        <Select value={shortcutValue.toggleKeyBehavior} onValueChange={(value: ToggleKeyBehavior) => void updateShortcut("toggle_key_behavior", value)}>
                            <SelectTrigger id="toggle-key-behavior" className="w-72"><SelectValue /></SelectTrigger>
                            <SelectContent>{TOGGLE_KEY_BEHAVIOR_OPTIONS.map((option) => <SelectItem key={option.value} value={option.value}>{option.label}</SelectItem>)}</SelectContent>
                        </Select>
                    </SettingsRow>
                    <SettingsRow label="入力開始時は既定で IME をオンにする" description="オフ（既定）の場合は Windows 標準 IME と同様にオフ状態で開始します。オンにすると、アプリを開いた直後から日本語入力を始められます。" htmlFor="initial-ime-open">
                        <Switch id="initial-ime-open" checked={shortcutValue.initialImeOpen} onCheckedChange={(value) => void updateShortcut("initial_ime_open", value)} />
                    </SettingsRow>
                    <SettingsRow label="Shift + 英字の動作" description="「大文字のみ直接入力」では Shift を押しながら入力した大文字だけを半角英字として入力し、続く小文字はかな入力のまま続けます。「一時英字モードに入る」では Shift + 英字で一時英字モードに入り、Shift 単押しまたは確定まで英字入力を続けます。" htmlFor="shift-alphabet-behavior">
                        <Select value={generalValue.shift_alphabet_behavior} onValueChange={(value: ShiftAlphabetBehavior) => void updateGeneralConfig("shift_alphabet_behavior", value)}>
                            <SelectTrigger id="shift-alphabet-behavior" className="w-72"><SelectValue /></SelectTrigger>
                            <SelectContent>{SHIFT_ALPHABET_BEHAVIOR_OPTIONS.map((option) => <SelectItem key={option.value} value={option.value}>{option.label}</SelectItem>)}</SelectContent>
                        </Select>
                    </SettingsRow>
                    {([
                        ["ctrl_space_toggle", "ctrlSpaceToggle", "Ctrl + Space"],
                        ["alt_backquote_toggle", "altBackquoteToggle", "Alt + `"],
                        ["eisu_toggle", "eisuToggle", "英数 (CapsLock)"],
                    ] as const).map(([key, stateKey, label]) => (
                        <SettingsRow key={key} label={label} htmlFor={key}>
                            <Switch id={key} checked={shortcutValue[stateKey]} onCheckedChange={(value) => void updateShortcut(key, value)} />
                        </SettingsRow>
                    ))}
                    <SettingsRow label="入力欄に合わせて自動切り替え" description="入力欄が英数字・数値・URL等を宣言している場合は英数、かな・漢字を宣言している場合は日本語で入力を始めます。入力中に切り替えたモードはそのまま使えます。" htmlFor="follow-input-scope-mode">
                        <Switch id="follow-input-scope-mode" checked={generalValue.follow_input_scope_mode} onCheckedChange={(value) => void updateGeneralConfig("follow_input_scope_mode", value)} />
                    </SettingsRow>
                </SettingsSection>
                <SettingsSection title="再変換">
                    <SettingsRow label="再変換キー" description="選択した文章はSpaceでも再変換できます。「無効」の場合はSpaceによる再変換も停止します。" htmlFor="reconversion-key">
                        <Select value={shortcutValue.reconversionKey} onValueChange={(value: ReconversionKey) => void updateShortcut("reconversion_key", value)}>
                            <SelectTrigger id="reconversion-key"><SelectValue /></SelectTrigger>
                            <SelectContent>{RECONVERSION_KEY_OPTIONS.map((option) => <SelectItem key={option.value} value={option.value}>{option.label}</SelectItem>)}</SelectContent>
                        </Select>
                    </SettingsRow>
                </SettingsSection>
                <SettingsSection title="ローマ字入力">
                    <SettingsRow label="ローマ字テーブル" description={`${romajiRows.length} 件`}>
                        <RomajiEditor rows={romajiRows} onSaved={setRomajiRows} />
                    </SettingsRow>
                </SettingsSection>
            </>}
            {page === "advanced" && <>
                <SettingsSection title="翻訳モード・選択文字翻訳（試験機能）">
                    <SettingsRow label="翻訳機能を有効にする" description="Ctrl+Tで専用翻訳入力バーを表示し、入力した日本語を英訳して確定します。文字選択中の翻訳ボタンやCtrl+Tで英→日フローティング翻訳も可能です。通常は使用時のみ翻訳サーバーを起動します。起動待ちを減らしたい場合は常時起動も選べます。翻訳モデルはインターネットからダウンロードします（0.8Bで約0.55GB）。" htmlFor="translation-input">
                        <Switch id="translation-input" checked={generalValue.experimental_translation} onCheckedChange={(value) => {
                            if (value) {
                                void ensureTranslationModel(generalValue.translation_model || "0.8b").then((ok) => {
                                    if (ok) void updateGeneralConfig("experimental_translation", true);
                                });
                            } else {
                                void updateGeneralConfig("experimental_translation", false);
                            }
                        }} />
                    </SettingsRow>
                    <SettingsRow label="コピー時に文字数・翻訳バーを表示" description="閲覧専用画面などでテキストをコピーした際、文字数と翻訳ボタンをカーソル付近に表示します。" htmlFor="copy-translation-popup">
                        <Switch id="copy-translation-popup" checked={generalValue.copy_translation_popup} onCheckedChange={(value) => void updateGeneralConfig("copy_translation_popup", value)} />
                    </SettingsRow>
                    <SettingsRow label="文字数・翻訳バーの自動消去" description="操作しないときに文字数・翻訳バーを自動で閉じるまでの時間です（ホバー中は消えません）。" htmlFor="selection-popup-dismiss">
                        <Select value={String(generalValue.selection_popup_auto_dismiss_secs)} onValueChange={(value) => void updateGeneralConfig("selection_popup_auto_dismiss_secs", Number(value))}>
                            <SelectTrigger id="selection-popup-dismiss" className="w-72"><SelectValue /></SelectTrigger>
                            <SelectContent>
                                <SelectItem value="2">2秒</SelectItem>
                                <SelectItem value="4">4秒（標準）</SelectItem>
                                <SelectItem value="8">8秒</SelectItem>
                                <SelectItem value="0">自動で消さない</SelectItem>
                            </SelectContent>
                        </Select>
                    </SettingsRow>
                    {generalValue.experimental_translation && (
                        <>
                            <SettingsRow label="翻訳サーバーを常時起動する" description="翻訳機能がONの間、サーバーとモデルを保持して起動待ちを減らします。OFFでは使用時だけ起動し、終了後にメモリを解放します。" htmlFor="translation-keep-alive">
                                <Switch id="translation-keep-alive" checked={generalValue.translation_keep_alive} onCheckedChange={(value) => void updateGeneralConfig("translation_keep_alive", value)} />
                            </SettingsRow>
                            <SettingsRow label="翻訳方向" description="「自動」では日本語入力を英語へ、それ以外を日本語へ訳します。「英語へ」「日本語へ」を選ぶと方向を固定します。" htmlFor="translation-target">
                                <Select value={generalValue.translation_target || "auto"} onValueChange={(value) => void updateGeneralConfig("translation_target", value)}>
                                    <SelectTrigger id="translation-target" className="w-72"><SelectValue /></SelectTrigger>
                                    <SelectContent>
                                        <SelectItem value="auto">自動（入力に応じて方向を判定）</SelectItem>
                                        <SelectItem value="en">常に英語へ</SelectItem>
                                        <SelectItem value="ja">常に日本語へ</SelectItem>
                                    </SelectContent>
                                </Select>
                            </SettingsRow>
                            <SettingsRow label="翻訳モデル" description="0.8Bは軽量・高速・省メモリでCPUでも快適に動作します。2Bはより高精度な翻訳が可能です。" htmlFor="translation-model">
                                <Select value={generalValue.translation_model || "0.8b"} onValueChange={(value) => void ensureTranslationModel(value).then((ok) => { if (ok) void updateGeneralConfig("translation_model", value); })}>
                                    <SelectTrigger id="translation-model" className="w-72"><SelectValue /></SelectTrigger>
                                    <SelectContent>
                                        <SelectItem value="0.8b">PLaMo 3 Translate 0.8B（推奨・軽量高速）</SelectItem>
                                        <SelectItem value="2b">PLaMo 3 Translate 2B（高精度・別途ダウンロード）</SelectItem>
                                    </SelectContent>
                                </Select>
                            </SettingsRow>
                        </>
                    )}
                </SettingsSection>
                <DebugSettings />
            </>}
            <AlertDialog open={translationInstall !== null} onOpenChange={(open) => { if (!open) cancelTranslationInstall(); }}>
                <AlertDialogContent>
                    <AlertDialogHeader>
                        <AlertDialogTitle>翻訳モデルをダウンロードしますか？</AlertDialogTitle>
                        <AlertDialogDescription>
                            翻訳モデル（{translationInstall?.modelId === "2b" ? "PLaMo 3 Translate 2B" : "PLaMo 3 Translate 0.8B"}、約{translationInstall?.sizeBytes ? Math.ceil(translationInstall.sizeBytes / 1_000_000) : 550} MB）はインストーラーに同梱されていません。
                            Hugging Faceからダウンロードします。インターネット接続が必要です。ダイアログを閉じると翻訳機能を有効にせず元に戻ります。
                        </AlertDialogDescription>
                    </AlertDialogHeader>
                    {translationProgress !== null && <p className="settings-description p-4" role="status" aria-live="polite">ダウンロード中… {translationProgress}%</p>}
                    <AlertDialogFooter>
                        <AlertDialogCancel onClick={() => cancelTranslationInstall()}>キャンセル</AlertDialogCancel>
                        <AlertDialogAction disabled={translationProgress !== null} onClick={() => void confirmTranslationDownload()}>ダウンロードして使う</AlertDialogAction>
                    </AlertDialogFooter>
                </AlertDialogContent>
            </AlertDialog>
        </div>
    );
};
