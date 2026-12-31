import { useEffect, useState } from "react";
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

  if (mode === "spotlight") return <SpotlightWindow />;
  return mode === "popup" ? <PopupCard /> : <MainWindow />;
}
