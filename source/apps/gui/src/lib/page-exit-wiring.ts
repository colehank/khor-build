// The one live Android page-exit broker and its side-effecting dependencies.
// The pure ordering lives in page-exit.ts; this file is what talks to the API
// and the held ledger. It is dormant on every face where singleExitPages is
// false, so desktop/iOS keep their per-tab exits unchanged.
import { useSyncExternalStore } from "react";
import { fetchTabs, goTab, type DeviceRow } from "@/api";
import type { ContentView } from "@/lib/content";
import { PageExitBroker, pageExitOf, planPageTabRetarget, type PageExit, type PageExitSnapshot } from "@/lib/page-exit";
import { closeAllPages, dropAllBorrows } from "@/views/held";

/** Move every persisted page tab (page kind + content kind with view=page) to
 * the chosen exit. Calls are sequential so a failure names the tab it stopped
 * at and the broker can leave the exit unusable instead of half-switched. */
export async function retargetPageTabs(next: PageExit): Promise<void> {
  const pages = await fetchTabs("page");
  const content = await fetchTabs("content");
  for (const item of planPageTabRetarget(next, pages.tabs, content.tabs)) {
    await goTab(item.kind, item.id, item.deviceId, item.url, item.title, item.view as ContentView | undefined);
  }
}

export const pageExit = new PageExitBroker({
  closePages: closeAllPages,
  dropBorrows: dropAllBorrows,
  retargetTabs: retargetPageTabs,
});

/** Subscribe a component to the broker. The snapshot object is replaced only
 * when a switch publishes, so useSyncExternalStore sees stable values. */
export function usePageExit(): PageExitSnapshot {
  return useSyncExternalStore(pageExit.subscribe, pageExit.getSnapshot, pageExit.getSnapshot);
}

/** Switch to the row the person chose; resolves only after cleanup and tab
 * retarget have finished. Callers await this before pointing a tab anywhere. */
export async function switchPageExitFor(device: DeviceRow): Promise<void> {
  await pageExit.switchTo(pageExitOf(device));
}
