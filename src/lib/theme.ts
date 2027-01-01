import type { AppTheme } from "../types";

export const THEME_STORAGE_KEY = "archiva:theme";

export function normalizeTheme(raw?: string | null): AppTheme {
  return raw?.trim().toLowerCase() === "dark" ? "dark" : "light";
}

export function getStoredTheme(): AppTheme {
  try {
    return normalizeTheme(window.localStorage.getItem(THEME_STORAGE_KEY));
  } catch {
    return "light";
  }
}

export function applyTheme(theme: AppTheme): void {
  const next = normalizeTheme(theme);
  document.documentElement.dataset.theme = next;
  try {
    window.localStorage.setItem(THEME_STORAGE_KEY, next);
  } catch {
    // ignore storage errors
  }
}

type ViewTransitionLike = {
  ready: Promise<void>;
};

type DocumentWithViewTransition = Document & {
  startViewTransition?: (callback: () => void) => ViewTransitionLike;
};

export function toggleThemeWithWave(
  nextTheme: AppTheme,
  origin?: { x: number; y: number } | HTMLElement | null,
  onCommit?: () => void
): void {
  const doc = document as DocumentWithViewTransition;
  const prefersReduced =
    typeof window !== "undefined" &&
    window.matchMedia?.("(prefers-reduced-motion: reduce)").matches;

  if (!doc.startViewTransition || prefersReduced) {
    applyTheme(nextTheme);
    onCommit?.();
    return;
  }

  let x = window.innerWidth / 2;
  let y = 0;
  if (origin instanceof HTMLElement) {
    const rect = origin.getBoundingClientRect();
    x = rect.left + rect.width / 2;
    y = rect.top + rect.height / 2;
  } else if (origin) {
    x = origin.x;
    y = origin.y;
  }

  const maxRadius = Math.hypot(
    Math.max(x, window.innerWidth - x),
    Math.max(y, window.innerHeight - y)
  );

  try {
    const transition = doc.startViewTransition(() => {
      applyTheme(nextTheme);
      onCommit?.();
    });
    transition.ready
      .then(() => {
        document.documentElement.animate(
          {
            clipPath: [
              `circle(0px at ${x}px ${y}px)`,
              `circle(${maxRadius}px at ${x}px ${y}px)`,
            ],
          },
          {
            duration: 520,
            easing: "cubic-bezier(0.22, 1, 0.36, 1)",
            pseudoElement: "::view-transition-new(root)",
          }
        );
      })
      .catch(() => {
        // ignore aborted view transition
      });
  } catch {
    applyTheme(nextTheme);
    onCommit?.();
  }
}
