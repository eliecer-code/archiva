import {
  FileArchive,
  FileAudio,
  FileCode2,
  FileImage,
  FileSpreadsheet,
  FileText,
  FileVideo,
  Folder,
  HardDrive,
  Package,
  Presentation,
} from "lucide-react";

interface CategoryBadgeProps {
  colorToken: string;
  size?: "md" | "lg";
}

export function CategoryBadge({ colorToken, size = "md" }: CategoryBadgeProps) {
  const iconSize = size === "lg" ? 19 : 16;

  const renderIcon = () => {
    switch (colorToken) {
      case "pdf":
      case "word":
      case "text":
        return <FileText size={iconSize} strokeWidth={1.75} className="cat-badge-icon" />;
      case "image":
        return <FileImage size={iconSize} strokeWidth={1.75} className="cat-badge-icon" />;
      case "sheet":
        return <FileSpreadsheet size={iconSize} strokeWidth={1.75} className="cat-badge-icon" />;
      case "slides":
        return <Presentation size={iconSize} strokeWidth={1.75} className="cat-badge-icon" />;
      case "video":
        return <FileVideo size={iconSize} strokeWidth={1.75} className="cat-badge-icon" />;
      case "audio":
        return <FileAudio size={iconSize} strokeWidth={1.75} className="cat-badge-icon" />;
      case "archive":
        return <FileArchive size={iconSize} strokeWidth={1.75} className="cat-badge-icon" />;
      case "installer":
        return <Package size={iconSize} strokeWidth={1.75} className="cat-badge-icon" />;
      case "system":
        return <HardDrive size={iconSize} strokeWidth={1.75} className="cat-badge-icon" />;
      case "code":
        return <FileCode2 size={iconSize} strokeWidth={1.75} className="cat-badge-icon" />;
      default:
        return <Folder size={iconSize} strokeWidth={1.75} className="cat-badge-icon" />;
    }
  };

  return (
    <div className="cat-badge" data-cat={colorToken || "other"} data-size={size} aria-hidden="true">
      {renderIcon()}
      <span className="cat-badge-dot" />
    </div>
  );
}
