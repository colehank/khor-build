import type { AcpUpdate } from "./acp-view";
import type { HistoryPaintStep } from "./history-paint";
import { historyResumeCursor, type HistoryWindow } from "./history-window";
import { splitAttachments } from "./paths";

export type TurnLocation = { entry: string; before: string; atMs?: number };
export type TurnPreview = TurnLocation & { prompt: string; reply?: string };

const excerpt = (text: string, size: number) => text.slice(0, size * 2).replace(/\s+/g, " ").trim().slice(0, size);

export function historyTurns(window: HistoryWindow, steps: readonly HistoryPaintStep[]): TurnPreview[] {
  const promptResources = new Set<string>();
  for (const page of window.pages) {
    for (const entry of page.entries) {
      if (entry.frame.kind !== "note") continue;
      const update = (entry.frame.update as { update?: AcpUpdate } | null)?.update;
      if (update?.sessionUpdate === "user_message_chunk" && update.content && !Array.isArray(update.content) && update.content.type !== "text")
        promptResources.add(entry.key);
    }
  }
  const turns: TurnPreview[] = [];
  let current: TurnPreview | undefined;
  let attachmentPrompt = false;
  for (const step of steps) {
    if (step.who === "boundary") {
      if (step.turn || step.missing) current = undefined;
      continue;
    }
    if (!("historyKey" in step)) continue;
    if (step.who === "sys") {
      current = undefined;
      continue;
    }
    if (step.who === "agent" && current && step.text.trim()) current.reply = excerpt(step.text, 240);
    const entry = step.historyEntries[0];
    let prompt: string;
    if (step.who === "user") {
      const { words, paths } = splitAttachments(step.text);
      prompt = words || paths.join(", ");
      if (current && attachmentPrompt) {
        if (words) current.prompt = excerpt(words, 160);
        attachmentPrompt = false;
        continue;
      }
      attachmentPrompt = false;
    } else if (step.who === "resource" && !current && promptResources.has(entry)) {
      prompt = step.name;
      attachmentPrompt = true;
    } else continue;
    const before = historyResumeCursor(window, entry);
    if (!before) continue;
    current = { entry, before, atMs: step.atMs, prompt: excerpt(prompt, 160) };
    turns.push(current);
  }
  return turns;
}
