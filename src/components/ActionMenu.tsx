import { useEffect, useRef, useState, type ReactNode } from "react";
import { ChevronDown } from "lucide-react";

interface ActionMenuProps {
  label: ReactNode;
  icon?: ReactNode;
  size?: "md" | "sm";
  align?: "left" | "right";
  width?: number;
  disabled?: boolean;
  children: (close: () => void) => ReactNode;
}

export function ActionMenu({
  label,
  icon,
  size = "md",
  align = "right",
  width = 240,
  disabled = false,
  children,
}: ActionMenuProps) {
  const [open, setOpen] = useState(false);
  const rootRef = useRef<HTMLDivElement | null>(null);

  useEffect(() => {
    if (!open) return;
    const onPointerDown = (ev: MouseEvent) => {
      if (rootRef.current && !rootRef.current.contains(ev.target as Node)) {
        setOpen(false);
      }
    };
    const onKeyDown = (ev: KeyboardEvent) => {
      if (ev.key === "Escape") setOpen(false);
    };
    document.addEventListener("mousedown", onPointerDown);
    document.addEventListener("keydown", onKeyDown);
    return () => {
      document.removeEventListener("mousedown", onPointerDown);
      document.removeEventListener("keydown", onKeyDown);
    };
  }, [open]);

  return (
    <div className="action-menu" ref={rootRef}>
      <button
        type="button"
        className={`btn ${size === "sm" ? "sm" : ""}`}
        disabled={disabled}
        aria-expanded={open}
        aria-haspopup="menu"
        onClick={() => setOpen((v) => !v)}
      >
        {icon}
        <span>{label}</span>
        <ChevronDown
          size={size === "sm" ? 12 : 13}
          style={{
            opacity: 0.7,
            transform: open ? "rotate(180deg)" : "none",
            transition: "transform 120ms ease",
          }}
        />
      </button>
      {open && (
        <div
          className={`action-menu-panel ${align === "left" ? "align-left" : "align-right"}`}
          style={{ minWidth: width }}
          role="menu"
        >
          {children(() => setOpen(false))}
        </div>
      )}
    </div>
  );
}
