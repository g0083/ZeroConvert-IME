import { createContext, useCallback, useContext, useEffect, useRef, useState, type ReactNode } from "react";
import { getVersion } from "@tauri-apps/api/app";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { toast } from "sonner";

export type UpdateCheck = {
    current_version: string;
    latest_version: string;
    latest_tag?: string;
    release_name?: string;
    release_url: string;
    release_notes?: string;
    installer_asset_name?: string | null;
    installer_size?: number | null;
    update_available: boolean;
};

export type UpdateProgress = {
    stage: "downloading" | "verifying" | "launching" | string;
    downloaded_bytes: number;
    total_bytes: number | null;
    percent: number | null;
    bytes_per_sec?: number | null;
};

type UpdateState = {
    version: string | null;
    result: UpdateCheck | null;
    progress: UpdateProgress | null;
    status: "idle" | "checking" | "starting" | "launched";
    error: string | null;
    check: () => Promise<void>;
    start: () => Promise<void>;
};

const LAST_NOTIFIED_VERSION_KEY = "zerocon.lastNotifiedUpdateVersion";
const UpdateContext = createContext<UpdateState | null>(null);

function maybeNotifyOsUpdate(next: UpdateCheck) {
    if (!next.update_available || !next.latest_version) return;
    try {
        if (window.localStorage.getItem(LAST_NOTIFIED_VERSION_KEY) === next.latest_version) {
            return;
        }
        window.localStorage.setItem(LAST_NOTIFIED_VERSION_KEY, next.latest_version);
    } catch {
        // Ignore storage restrictions and still attempt OS notification once.
    }
    void invoke("notify_update_available", {
        latestVersion: next.latest_version,
        releaseName: next.release_name ?? null,
    }).catch(() => {
        // OS notification is best effort.
    });
}

export function UpdateProvider({ children }: { children: ReactNode }) {
    const [version, setVersion] = useState<string | null>(null);
    const [result, setResult] = useState<UpdateCheck | null>(null);
    const [progress, setProgress] = useState<UpdateProgress | null>(null);
    const [status, setStatus] = useState<UpdateState["status"]>("idle");
    const [error, setError] = useState<string | null>(null);
    const busy = useRef(false);
    const checkedOnStartup = useRef(false);

    useEffect(() => {
        let unlisten: (() => void) | null = null;
        let disposed = false;
        void listen<UpdateProgress>("update-progress", (event) => {
            if (!disposed) {
                setProgress(event.payload);
            }
        }).then((fn) => {
            if (disposed) {
                fn();
            } else {
                unlisten = fn;
            }
        }).catch(() => {
            // Non-Tauri preview environments do not expose event listeners.
        });
        return () => {
            disposed = true;
            unlisten?.();
        };
    }, []);

    const check = useCallback(async () => {
        if (busy.current) return;
        busy.current = true;
        setStatus("checking");
        setError(null);
        try {
            const next = await invoke<UpdateCheck>("check_for_updates");
            setResult(next);
            maybeNotifyOsUpdate(next);
        } catch (error) {
            // Keep a known available update when a later check fails.
            setError(String(error));
        } finally {
            busy.current = false;
            setStatus("idle");
        }
    }, []);

    const start = useCallback(async () => {
        if (busy.current) return;
        busy.current = true;
        setStatus("starting");
        setProgress({
            stage: "downloading",
            downloaded_bytes: 0,
            total_bytes: result?.installer_size ?? null,
            percent: 0,
            bytes_per_sec: null,
        });
        setError(null);
        try {
            await invoke("start_update");
            // The helper can still be running; keep this session locked until restart.
            setStatus("launched");
            toast("アップデートを開始しました");
        } catch (error) {
            busy.current = false;
            setStatus("idle");
            setProgress(null);
            setError(String(error));
            toast("アップデートを開始できませんでした");
        }
    }, [result?.installer_size]);

    useEffect(() => {
        if (checkedOnStartup.current) return;
        checkedOnStartup.current = true;
        void getVersion().then(setVersion).catch(() => setVersion(null));
        void check();
    }, [check]);

    return (
        <UpdateContext.Provider value={{ version, result, progress, status, error, check, start }}>
            {children}
        </UpdateContext.Provider>
    );
}

export function useUpdates() {
    const value = useContext(UpdateContext);
    if (!value) throw new Error("UpdateProvider is required");
    return value;
}
