const NATIVE_HOST = "com.archiva.desktop";

const statusPill = document.getElementById("status-pill");
const enabledToggle = document.getElementById("enabled-toggle");
const hintText = document.getElementById("hint-text");
const buttons = Array.from(document.querySelectorAll(".segmented button"));

function paintThreshold(mb) {
  for (const btn of buttons) {
    btn.dataset.active = String(Number(btn.dataset.mb) === mb);
  }
}

async function init() {
  const data = await chrome.storage.local.get({ enabled: true, minSizeMb: 0 });
  enabledToggle.checked = Boolean(data.enabled);
  paintThreshold(Number(data.minSizeMb) || 0);

  enabledToggle.addEventListener("change", () => {
    void chrome.storage.local.set({ enabled: enabledToggle.checked });
  });

  for (const btn of buttons) {
    btn.addEventListener("click", () => {
      const mb = Number(btn.dataset.mb) || 0;
      paintThreshold(mb);
      void chrome.storage.local.set({ minSizeMb: mb });
    });
  }

  chrome.runtime.sendNativeMessage(NATIVE_HOST, { action: "ping" }, (resp) => {
    if (chrome.runtime.lastError) {
      statusPill.dataset.ok = "false";
      statusPill.textContent = "Sin puente";
      hintText.textContent =
        "Abre Archiva al menos una vez para registrar el puente nativo de Windows.";
      return;
    }
    if (resp && resp.ok) {
      statusPill.dataset.ok = "true";
      statusPill.textContent = `Conectado v${resp.version || ""}`.trim();
    } else {
      statusPill.dataset.ok = "false";
      statusPill.textContent = "Archiva cerrado";
      hintText.textContent =
        "Al iniciar una descarga, la extensión abrirá Archiva automáticamente.";
    }
  });
}

void init();
