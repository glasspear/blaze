import { useEffect, useMemo, useRef, useState } from "react";
import { Search } from "lucide-react";

export interface CommandItem {
  id: string;
  section: "Navigate" | "Actions" | "Activities";
  label: string;
  hint?: string;
  disabled?: boolean;
  onSelect: () => void;
}

interface CommandPaletteProps {
  open: boolean;
  items: CommandItem[];
  onClose: () => void;
}

export function CommandPalette({ open, items, onClose }: CommandPaletteProps) {
  const [query, setQuery] = useState("");
  const [activeIdx, setActiveIdx] = useState(0);
  const inputRef = useRef<HTMLInputElement>(null);

  useEffect(() => {
    if (open) {
      setQuery("");
      setActiveIdx(0);
      setTimeout(() => inputRef.current?.focus(), 0);
    }
  }, [open]);

  const filtered = useMemo(() => {
    const q = query.trim().toLowerCase();
    const matched = q
      ? items.filter(
          (item) =>
            !item.disabled &&
            (item.label.toLowerCase().includes(q) ||
              (item.hint?.toLowerCase().includes(q) ?? false) ||
              item.section.toLowerCase().includes(q))
        )
      : items.filter((item) => !item.disabled);
    const nav = matched.filter((i) => i.section === "Navigate");
    const acts = matched.filter((i) => i.section === "Actions");
    const recent = matched.filter((i) => i.section === "Activities").slice(0, 8);
    return [...acts, ...nav, ...recent];
  }, [items, query]);

  useEffect(() => {
    if (activeIdx >= filtered.length) {
      setActiveIdx(Math.max(0, filtered.length - 1));
    }
  }, [filtered.length, activeIdx]);

  if (!open) return null;

  const sections: CommandItem["section"][] = ["Actions", "Navigate", "Activities"];
  let flatCounter = -1;

  return (
    <div
      className="cmdk-backdrop"
      onMouseDown={(e) => {
        if (e.target === e.currentTarget) onClose();
      }}
    >
      <div className="cmdk-dialog" role="dialog" aria-label="Command palette">
        <div className="cmdk-input-row">
          <Search size={15} className="muted" />
          <input
            ref={inputRef}
            className="cmdk-input"
            placeholder="Jump to a view, action, or activity..."
            value={query}
            onChange={(e) => {
              setQuery(e.target.value);
              setActiveIdx(0);
            }}
            onKeyDown={(e) => {
              if (e.key === "Escape") {
                e.preventDefault();
                onClose();
              } else if (e.key === "ArrowDown") {
                e.preventDefault();
                setActiveIdx((i) => (filtered.length > 0 ? (i + 1) % filtered.length : 0));
              } else if (e.key === "ArrowUp") {
                e.preventDefault();
                setActiveIdx((i) =>
                  filtered.length > 0 ? (i - 1 + filtered.length) % filtered.length : 0
                );
              } else if (e.key === "Enter" && filtered[activeIdx]) {
                e.preventDefault();
                const chosen = filtered[activeIdx];
                onClose();
                chosen.onSelect();
              }
            }}
          />
          <span className="pill" style={{ fontSize: 10 }}>
            ESC
          </span>
        </div>

        <div className="cmdk-list">
          {filtered.length === 0 ? (
            <div className="muted" style={{ padding: "18px 12px", textAlign: "center", fontSize: 13 }}>
              No matching commands or activities.
            </div>
          ) : (
            sections.map((section) => {
              const group = filtered.filter((i) => i.section === section);
              if (group.length === 0) return null;
              return (
                <div key={section}>
                  <div className="cmdk-section">{section}</div>
                  {group.map((item) => {
                    flatCounter++;
                    const idx = flatCounter;
                    return (
                      <button
                        key={item.id}
                        type="button"
                        className={`cmdk-item ${idx === activeIdx ? "active" : ""}`}
                        onMouseEnter={() => setActiveIdx(idx)}
                        onClick={() => {
                          onClose();
                          item.onSelect();
                        }}
                      >
                        <span>{item.label}</span>
                        {item.hint && (
                          <span className="muted" style={{ fontSize: 11.5 }}>
                            {item.hint}
                          </span>
                        )}
                      </button>
                    );
                  })}
                </div>
              );
            })
          )}
        </div>
      </div>
    </div>
  );
}
