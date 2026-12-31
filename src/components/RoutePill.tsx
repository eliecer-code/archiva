import { ArrowRight, FolderPlus } from "lucide-react";

interface RoutePillProps {
  origin: string;
  destination: string;
  isNewFolder?: boolean;
  isCustom?: boolean;
}

export function RoutePill({
  origin,
  destination,
  isNewFolder = false,
  isCustom = false,
}: RoutePillProps) {
  return (
    <div className="route-pill">
      <div className="route-track" title={`${origin} → ${destination}`}>
        <span className="route-origin">{origin}</span>
        <span className="route-line" aria-hidden="true">
          <span className="route-node" />
          <span className="route-dash" />
          <ArrowRight size={11} strokeWidth={2} className="mi-route-arrow" />
        </span>
        <span className="route-dest">{destination}</span>
      </div>
      {isNewFolder && (
        <span className="route-tag" data-variant="new">
          <FolderPlus size={10} strokeWidth={2} aria-hidden="true" />
          Carpeta nueva
        </span>
      )}
      {isCustom && (
        <span className="route-tag" data-variant="custom">
          Personalizada
        </span>
      )}
    </div>
  );
}
