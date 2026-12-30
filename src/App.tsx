import { useEffect, useState } from "react";
import { MainWindow } from "./components/MainWindow";
import { PopupCard } from "./components/PopupCard";

function getModeFromHash(): "main" | "popup" {
  return window.location.hash.startsWith("#/popup") ? "popup" : "main";
}

export function App() {
  const [mode, setMode] = useState<"main" | "popup">(getModeFromHash);

  useEffect(() => {
    const sync = () => setMode(getModeFromHash());
    window.addEventListener("hashchange", sync);
    return () => window.removeEventListener("hashchange", sync);
  }, []);

  useEffect(() => {
    document.body.classList.toggle("is-popup", mode === "popup");
    document.documentElement.style.background = mode === "popup" ? "transparent" : "";
  }, [mode]);

  return mode === "popup" ? <PopupCard /> : <MainWindow />;
}
