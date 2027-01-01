import { useEffect, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { isTauriRuntime } from "../lib/format";
import { applyTheme, normalizeTheme } from "../lib/theme";
import type { AppSnapshot } from "../types";
import { QuickSearch } from "./QuickSearch";

export function SpotlightWindow() {
  const [snapshot, setSnapshot] = useState<AppSnapshot | null>(null);
  const [focusSignal, setFocusSignal] = useState(0);

  useEffect(() => {
    if (!isTauriRuntime()) return;

    let cancelled = false;

    invoke<AppSnapshot>("get_snapshot")
      .then((data) => {
        if (!cancelled) {
          if (data.config.theme) applyTheme(normalizeTheme(data.config.theme));
          setSnapshot(data);
        }
      })
      .catch(() => {});

    let unlistenState: (() => void) | undefined;
    let unlistenOpen: (() => void) | undefined;

    listen<AppSnapshot>("archiva:state-updated", (event) => {
      if (!cancelled) {
        if (event.payload.config.theme) {
          applyTheme(normalizeTheme(event.payload.config.theme));
        }
        setSnapshot(event.payload);
      }
    }).then((fn) => {
      if (cancelled) fn();
      else unlistenState = fn;
    });

    listen("archiva:open-spotlight", () => {
      if (!cancelled) setFocusSignal((n) => n + 1);
    }).then((fn) => {
      if (cancelled) fn();
      else unlistenOpen = fn;
    });

    return () => {
      cancelled = true;
      unlistenState?.();
      unlistenOpen?.();
    };
  }, []);

  return (
    <QuickSearch
      standalone
      open={true}
      defaultScope="pc"
      focusSignal={focusSignal}
      onClose={() => {
        if (isTauriRuntime()) void invoke("hide_spotlight");
      }}
      onDialogOpenChange={(isOpen) => {
        if (isTauriRuntime()) void invoke("set_spotlight_dialog_open", { open: isOpen });
      }}
      watchDir={snapshot?.config.watch_dir ?? ""}
      searchRoots={snapshot?.config.search_roots ?? []}
      history={snapshot?.history ?? []}
      downloads={snapshot?.downloads ?? []}
      rules={snapshot?.config.rules ?? []}
      onSelectRule={() => {
        if (isTauriRuntime()) void invoke("open_main_rules");
      }}
    />
  );
}
