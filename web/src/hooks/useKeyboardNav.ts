import { useEffect } from "react";

interface UseKeyboardNavOptions {
  rowCount: number;
  selectedIndex: number;
  onSelectIndex: (next: number) => void;
  onOpenSelected: () => void;
  onToggleLive: () => void;
  onFocusQuery: () => void;
  onEscape: () => void;
}

export function useKeyboardNav({
  rowCount,
  selectedIndex,
  onSelectIndex,
  onOpenSelected,
  onToggleLive,
  onFocusQuery,
  onEscape,
}: UseKeyboardNavOptions) {
  useEffect(() => {
    const handler = (e: KeyboardEvent) => {
      const target = e.target as HTMLElement | null;
      const isTyping =
        target != null &&
        (target.tagName === "INPUT" ||
          target.tagName === "TEXTAREA" ||
          target.isContentEditable);

      if (e.key === "Escape") {
        onEscape();
        return;
      }

      if (isTyping) return;

      if (e.key === "/") {
        e.preventDefault();
        onFocusQuery();
        return;
      }

      if (e.key === " ") {
        e.preventDefault();
        onToggleLive();
        return;
      }

      if (e.key === "j" || e.key === "ArrowDown") {
        e.preventDefault();
        if (rowCount > 0) {
          onSelectIndex(Math.min(rowCount - 1, selectedIndex + 1));
        }
        return;
      }

      if (e.key === "k" || e.key === "ArrowUp") {
        e.preventDefault();
        if (rowCount > 0) {
          onSelectIndex(Math.max(0, selectedIndex - 1));
        }
        return;
      }

      if (e.key === "Enter" && selectedIndex >= 0 && selectedIndex < rowCount) {
        e.preventDefault();
        onOpenSelected();
      }
    };

    window.addEventListener("keydown", handler);
    return () => window.removeEventListener("keydown", handler);
  }, [
    rowCount,
    selectedIndex,
    onSelectIndex,
    onOpenSelected,
    onToggleLive,
    onFocusQuery,
    onEscape,
  ]);
}
