const NATIVE_HOST = "com.archiva.desktop";
const handledDownloads = new Set();

async function getSettings() {
  const data = await chrome.storage.local.get({
    enabled: true,
    minSizeMb: 0,
  });
  return {
    enabled: Boolean(data.enabled),
    minSizeMb: Number(data.minSizeMb) || 0,
  };
}

async function buildCookieHeader(url) {
  try {
    const cookies = await chrome.cookies.getAll({ url });
    if (!Array.isArray(cookies) || cookies.length === 0) return "";
    return cookies.map((c) => `${c.name}=${c.value}`).join("; ");
  } catch {
    return "";
  }
}

function isInterceptableUrl(url) {
  if (!url) return false;
  return url.startsWith("http://") || url.startsWith("https://");
}

function sendToArchiva(payload) {
  return new Promise((resolve) => {
    try {
      chrome.runtime.sendNativeMessage(NATIVE_HOST, payload, (response) => {
        if (chrome.runtime.lastError) {
          resolve({ accepted: false, reason: chrome.runtime.lastError.message });
          return;
        }
        resolve(response || { accepted: false });
      });
    } catch (err) {
      resolve({ accepted: false, reason: String(err) });
    }
  });
}

function extractBaseName(pathOrName) {
  if (!pathOrName) return "";
  const base = pathOrName.split(/[\\/]/).pop() || "";
  return base.trim();
}

// Use onDeterminingFilename so Chrome/Edge/Brave already resolved Content-Disposition
// and the real filename (e.g. "video.mp4") instead of an opaque URL token.
chrome.downloads.onDeterminingFilename.addListener((item, suggest) => {
  if (handledDownloads.has(item.id)) {
    suggest();
    return false;
  }

  const url = item.finalUrl || item.url;
  if (!isInterceptableUrl(url)) {
    suggest();
    return false;
  }

  handledDownloads.add(item.id);
  setTimeout(() => handledDownloads.delete(item.id), 30000);

  (async () => {
    try {
      const settings = await getSettings();
      if (!settings.enabled) {
        suggest();
        return;
      }

      const minBytes = settings.minSizeMb * 1024 * 1024;
      if (minBytes > 0 && item.fileSize > 0 && item.fileSize < minBytes) {
        suggest();
        return;
      }

      const cookies = await buildCookieHeader(url);
      const filename = extractBaseName(item.filename);

      const response = await sendToArchiva({
        action: "intercept",
        url,
        filename: filename || null,
        referrer: item.referrer || null,
        cookies: cookies || null,
        userAgent: navigator.userAgent,
        fileSize: item.fileSize > 0 ? item.fileSize : null,
      });

      if (response && response.accepted === true) {
        suggest();
        chrome.downloads.cancel(item.id, () => {
          void chrome.runtime.lastError;
          chrome.downloads.erase({ id: item.id }, () => {
            void chrome.runtime.lastError;
          });
        });
        return;
      }
    } catch {
      // Fall through to let the browser download continue safely.
    }
    suggest();
  })();

  return true;
});
