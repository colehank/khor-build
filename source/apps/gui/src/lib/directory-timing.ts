import { faceNote, inApp } from "@/api";

// Enabled for diagnostic builds. Paths and machine names are held only to
// correlate the active navigation, and never written to the log.
const enabled = import.meta.env.VITE_KHOR_DIRECTORY_TIMING === "1";

interface Navigation {
  machine: string;
  path: string;
  clicked: number;
  clickedAt: number;
  id: number;
  invokedAt?: number;
  submitted?: number;
  replied?: number;
}

let pending: Navigation | undefined;
let lastId = 0;

export function beginDirectoryTiming(machine: string, path: string) {
  if (!enabled) return;
  const at = Date.now();
  // Keep IDs monotonic within the page, including during a wall clock step.
  lastId = Math.max(at, lastId + 1);
  pending = { machine, path, clicked: performance.now(), clickedAt: at, id: lastId };
}

export function pendingDirectoryTiming(machine: string) {
  return pending?.machine === machine ? pending : undefined;
}

export function startDirectoryRequest(machine: string, path: string) {
  const navigation = pendingDirectoryTiming(machine);
  if (navigation?.path !== path || navigation.submitted !== undefined) return;
  navigation.submitted = performance.now();
  return {
    invoked: () => {
      const invokedAt = Date.now();
      navigation.invokedAt = invokedAt;
      return { id: navigation.id, clickedAt: navigation.clickedAt, invokedAt };
    },
    replied: () => { navigation.replied = performance.now(); },
  };
}

export function reportDirectoryTiming(navigation: Navigation, outcome: "visible" | "refused") {
  if (pending !== navigation) return;
  pending = undefined;
  const now = performance.now();
  const { clicked, submitted, replied } = navigation;
  const result = {
    at: Date.now(),
    id: navigation.id,
    invokedAt: navigation.invokedAt ?? null,
    outcome,
    clickToEndMs: Math.round(now - clicked),
    clickToSubmitMs: submitted === undefined ? null : Math.round(submitted - clicked),
    submitToReplyMs: submitted === undefined || replied === undefined ? null : Math.round(replied - submitted),
    replyToEndMs: replied === undefined ? null : Math.round(now - replied),
  };
  note("directory timing", result);
}

function note(kind: string, record: object) {
  const line = kind + " " + JSON.stringify(record);
  if (inApp) void faceNote(line).catch(() => {});
  else console.info(line);
}
