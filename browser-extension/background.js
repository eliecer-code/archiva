const NATIVE_HOST = "com.archiva.desktop";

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

chrome.downloads.onCreated.addListener(async (item) => {
  try {
    const url = item.finalUrl || item.url;
    if (!isInterceptableUrl(url)) return;

    const settings = await getSettings();
    if (!settings.enabled) return;

    const minBytes = settings.minSizeMb * 1024 * 1024;
    if (minBytes > 0 && item.fileSize > 0 && item.fileSize < minBytes) {
      return;
    }

    const cookies = await buildCookieHeader(url);
    const filename = item.filename ? item.filename.split(/[\\/]/).pop() : "";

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
      chrome.downloads.cancel(item.id, () => {
        void chrome.runtime.lastError;
        chrome.downloads.erase({ id: item.id }, () => {
          void chrome.runtime.lastError;
        });
      });
    }
  } catch {
    // Allow browser download to continue normally on any unexpected error.
  }
});
