// Pointer capability is shared by controls, independent of viewport width.
// One media subscription also keeps server-rendered source checks window-free.
import { useSyncExternalStore } from "react";

const COARSE = "(pointer: coarse)";
let media: MediaQueryList | undefined;
const listeners = new Set<() => void>();
const query = () => {
  if (typeof window === "undefined" || typeof window.matchMedia !== "function") return undefined;
  return media ??= window.matchMedia(COARSE);
};
const changed = () => { for (const listener of listeners) listener(); };
const subscribe = (listener: () => void) => {
  const current = query();
  if (!current) return () => {};
  if (listeners.size === 0) current.addEventListener("change", changed);
  listeners.add(listener);
  return () => {
    listeners.delete(listener);
    if (listeners.size === 0) current.removeEventListener("change", changed);
  };
};
const snapshot = () => query()?.matches ?? false;
const serverSnapshot = () => false;

export function useCoarse(): boolean {
  return useSyncExternalStore(subscribe, snapshot, serverSnapshot);
}
