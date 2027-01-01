import { useEffect, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { isTauriRuntime } from "./lib/format";
import { applyTheme, normalizeTheme } from "./lib/theme";
import type { AppSnapshot, AppTheme } from "./types";
import { MainWindow } from "./components/MainWindow";
import { PopupCard } from "./components/PopupCard";
import { SpotlightWindow } from "./components/SpotlightWindow";

type WindowMode = "main" | "popup" | "spotlight";

function getModeFromHash(): WindowMode {
  if (window.location.hash.startsWith("#/popup")) return "popup";
  if (window.location.hash.startsWith("#/spotlight")) return "spotlight";
  return "main";
}

export function App() {
  const [mode, setMode] = useState<WindowMode>(getModeFromHash);

  useEffect(() => {
    const sync = () => setMode(getModeFromHash());
    window.addEventListener("hashchange", sync);
    return () => window.removeEventListener("hashchange", sync);
  }, []);

  useEffect(() => {
    document.body.classList.toggle("is-popup", mode === "popup");
    document.body.classList.toggle("is-spotlight", mode === "spotlight");
    document.documentElement.style.background = mode !== "main" ? "transparent" : "";
  }, [mode]);

  useEffect(() => {
    if (!isTauriRuntime()) return;

    let cancelled = false;
    let unlistenTheme: (() => void) | undefined;

    listen<AppTheme>("archiva:theme-changed", (event) => {
      if (!cancelled) applyTheme(normalizeTheme(event.payload));
    }).then((fn) => {
      if (cancelled) fn();
      else unlistenTheme = fn;
    });

    if (mode !== "main") {
      invoke<AppSnapshot>("get_snapshot")
        .then((data) => {
          if (!cancelled && data.config.theme) {
            applyTheme(normalizeTheme(data.config.theme));
          }
        })
        .catch(() => {});
    }

    return () => {
      cancelled = true;
      unlistenTheme?.();
    };
  }, [mode]);

  if (mode === "spotlight") return <SpotlightWindow />;
  return mode === "popup" ? <PopupCard /> : <MainWindow />;
}
