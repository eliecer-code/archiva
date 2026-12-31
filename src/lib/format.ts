export function formatBytes(bytes: number): string {
  if (!Number.isFinite(bytes) || bytes <= 0) return "0 B";
  const units = ["B", "KB", "MB", "GB", "TB"];
  const idx = Math.min(Math.floor(Math.log(bytes) / Math.log(1024)), units.length - 1);
  const val = bytes / Math.pow(1024, idx);
  if (idx === 0) return `${Math.round(val)} B`;
  return `${val >= 100 ? Math.round(val) : val.toFixed(1).replace(".", ",")} ${units[idx]}`;
}

export function formatTime(iso: string): string {
  const date = new Date(iso);
  if (Number.isNaN(date.getTime())) return "--:--";
  const now = new Date();
  const sameDay =
    date.getFullYear() === now.getFullYear() &&
    date.getMonth() === now.getMonth() &&
    date.getDate() === now.getDate();

  const hhmm = date.toLocaleTimeString("es-ES", {
    hour: "2-digit",
    minute: "2-digit",
    hour12: false,
  });

  if (sameDay) return hhmm;
  const dayMonth = date.toLocaleDateString("es-ES", {
    day: "2-digit",
    month: "short",
  });
  return `${dayMonth} ${hhmm}`;
}

export function isDriveRoot(path: string): boolean {
  if (!path) return false;
  const cleaned = path.trim().replace(/^\\\\\?\\/, "");
  return /^[a-zA-Z]:[\\/]*$/.test(cleaned);
}

export function normalizePathKey(path: string): string {
  const cleaned = path.trim().replace(/^\\\\\?\\/, "");
  if (/^[a-zA-Z]:[\\/]*$/.test(cleaned)) {
    return `${cleaned[0].toLowerCase()}:\\`;
  }
  return cleaned.replace(/[\\/]+$/, "").toLowerCase();
}

export function baseFolderName(path: string): string {
  if (!path) return "Descargas";
  const trimmed = path.trim().replace(/^\\\\\?\\/, "");
  if (/^[a-zA-Z]:[\\/]*$/.test(trimmed)) {
    return `Disco ${trimmed[0].toUpperCase()}:`;
  }
  const cleaned = trimmed.replace(/[\\/]+$/, "");
  const parts = cleaned.split(/[\\/]/);
  const last = parts[parts.length - 1];
  if (!last) return trimmed;
  if (last.toLowerCase() === "downloads") return "Descargas";
  return last;
}

export function compactPath(path: string, maxLen = 46): string {
  if (!path || path.length <= maxLen) return path;
  const sep = path.includes("\\") ? "\\" : "/";
  const parts = path.split(/[\\/]/);
  if (parts.length <= 3) {
    return `${path.slice(0, Math.floor(maxLen / 2) - 2)}…${path.slice(-Math.floor(maxLen / 2) + 1)}`;
  }
  const head = parts[0];
  const tail = parts.slice(-2).join(sep);
  const candidate = `${head}${sep}…${sep}${tail}`;
  if (candidate.length <= maxLen + 8) return candidate;
  return `${head}${sep}…${sep}${parts[parts.length - 1]}`;
}

export const CATEGORY_COLOR_OPTIONS = [
  { token: "pdf", label: "Rojo PDF" },
  { token: "image", label: "Cian Imagen" },
  { token: "word", label: "Azul Documento" },
  { token: "sheet", label: "Verde Hoja" },
  { token: "slides", label: "Naranja Presentación" },
  { token: "video", label: "Índigo Video" },
  { token: "audio", label: "Turquesa Audio" },
  { token: "archive", label: "Ámbar Archivo" },
  { token: "installer", label: "Pizarra Instalador" },
  { token: "system", label: "Grafito Sistema" },
  { token: "text", label: "Acero Texto" },
  { token: "other", label: "Neutro Otro" },
] as const;

export function isTauriRuntime(): boolean {
  return typeof window !== "undefined" && "__TAURI_INTERNALS__" in window;
}
