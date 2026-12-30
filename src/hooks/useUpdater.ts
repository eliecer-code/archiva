import { useCallback, useEffect, useRef, useState } from "react";
import { getVersion } from "@tauri-apps/api/app";
import { check, type Update } from "@tauri-apps/plugin-updater";
import { relaunch } from "@tauri-apps/plugin-process";
import { isTauriRuntime } from "../lib/format";

export type UpdateStatus =
  | "idle"
  | "checking"
  | "up-to-date"
  | "available"
  | "downloading"
  | "installing"
  | "error";

export interface UpdaterState {
  currentVersion: string;
  status: UpdateStatus;
  availableVersion: string | null;
  releaseNotes: string | null;
  progress: number;
  errorMessage: string | null;
  checkForUpdates: (silent?: boolean) => Promise<void>;
  installUpdate: () => Promise<void>;
}

export function useUpdater(autoCheckEnabled: boolean): UpdaterState {
  const [currentVersion, setCurrentVersion] = useState("0.1.0");
  const [status, setStatus] = useState<UpdateStatus>("idle");
  const [availableVersion, setAvailableVersion] = useState<string | null>(null);
  const [releaseNotes, setReleaseNotes] = useState<string | null>(null);
  const [progress, setProgress] = useState(0);
  const [errorMessage, setErrorMessage] = useState<string | null>(null);

  const pendingUpdateRef = useRef<Update | null>(null);
  const autoCheckedRef = useRef(false);

  useEffect(() => {
    if (!isTauriRuntime()) return;
    getVersion()
      .then((ver) => {
        if (ver) setCurrentVersion(ver);
      })
      .catch(() => {
        // Keep fallback version
      });
  }, []);

  const checkForUpdates = useCallback(async (silent = false) => {
    if (!isTauriRuntime()) return;
    if (!silent) {
      setStatus("checking");
      setErrorMessage(null);
    }

    try {
      const update = await check();
      if (update) {
        pendingUpdateRef.current = update;
        setAvailableVersion(update.version);
        setReleaseNotes(update.body?.trim() || null);
        setStatus("available");
      } else {
        pendingUpdateRef.current = null;
        setAvailableVersion(null);
        setReleaseNotes(null);
        if (!silent) {
          setStatus("up-to-date");
        }
      }
    } catch {
      if (!silent) {
        setStatus("error");
        setErrorMessage(
          "No se pudo comprobar si hay actualizaciones. Verifica tu conexión a internet o si ya existe una versión publicada."
        );
      }
    }
  }, []);

  const installUpdate = useCallback(async () => {
    const update = pendingUpdateRef.current;
    if (!update) return;

    setStatus("downloading");
    setProgress(0);
    setErrorMessage(null);

    try {
      let totalBytes = 0;
      let downloadedBytes = 0;

      await update.downloadAndInstall((event) => {
        if (event.event === "Started") {
          totalBytes = event.data.contentLength ?? 0;
          downloadedBytes = 0;
          setProgress(0);
        } else if (event.event === "Progress") {
          downloadedBytes += event.data.chunkLength;
          if (totalBytes > 0) {
            setProgress(Math.min(1, downloadedBytes / totalBytes));
          }
        } else if (event.event === "Finished") {
          setProgress(1);
          setStatus("installing");
        }
      });

      setStatus("installing");
      await relaunch();
    } catch {
      setStatus("error");
      setErrorMessage(
        "No se pudo descargar o instalar la actualización. Intenta nuevamente más tarde."
      );
    }
  }, []);

  useEffect(() => {
    if (!autoCheckEnabled || autoCheckedRef.current || !isTauriRuntime()) return;
    autoCheckedRef.current = true;
    const timer = window.setTimeout(() => {
      void checkForUpdates(true);
    }, 4000);
    return () => window.clearTimeout(timer);
  }, [autoCheckEnabled, checkForUpdates]);

  return {
    currentVersion,
    status,
    availableVersion,
    releaseNotes,
    progress,
    errorMessage,
    checkForUpdates,
    installUpdate,
  };
}
