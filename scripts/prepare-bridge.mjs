import { execSync } from "node:child_process";
import fs from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";

const __dirname = path.dirname(fileURLToPath(import.meta.url));
const root = path.resolve(__dirname, "..");
const srcTauri = path.join(root, "src-tauri");
const binariesDir = path.join(srcTauri, "binaries");
const sidecarExe = path.join(binariesDir, "archiva-bridge-x86_64-pc-windows-msvc.exe");
const builtExe = path.join(srcTauri, "target", "release", "archiva-bridge.exe");

fs.mkdirSync(binariesDir, { recursive: true });

// Ensure Tauri build.rs sees the externalBin path while compiling the sidecar itself.
let createdPlaceholder = false;
if (!fs.existsSync(sidecarExe)) {
  fs.writeFileSync(sidecarExe, Buffer.alloc(0));
  createdPlaceholder = true;
}

try {
  console.log("[prepare-bridge] Building archiva-bridge (release)...");
  execSync("cargo build --manifest-path src-tauri/Cargo.toml --release --bin archiva-bridge", {
    cwd: root,
    stdio: "inherit",
  });
  fs.copyFileSync(builtExe, sidecarExe);
  console.log(`[prepare-bridge] Copied sidecar to ${sidecarExe}`);
} catch (err) {
  if (createdPlaceholder && fs.existsSync(sidecarExe)) {
    fs.unlinkSync(sidecarExe);
  }
  throw err;
}
