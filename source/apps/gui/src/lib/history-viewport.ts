import {measureRead} from './read-performance';
/** One coordinate contract for the turn rail, source scrollbar and reading
 * anchors. Loading space and hidden rows never count as conversation text. */
export function historyComposerRoom(element: HTMLElement): number {
  const screen=element.closest<HTMLElement>('[data-session-screen]')??element.closest<HTMLElement>('[data-chat-surface]');
  return Math.max(0,parseFloat(screen?.style?.getPropertyValue('--chat-composer-room')??'')||0);
}
export function historyReadingTop(element: HTMLElement): number {
  const view = element.getBoundingClientRect();
  const header=element.closest<HTMLElement>('[data-session-screen]')?.querySelector<HTMLElement>(':scope > [data-session-header][data-band-material=glass]');
  const area=element.parentElement;
  const edge=area?.matches('.lg-scroll-area[data-bar]')?area.querySelector<HTMLElement>(':scope > .lg-scroll-edge[data-bar]'):null;
  // The SDK owns the overlay depth even while its blur is idle at the top.
  // Reading anchors must skip text concealed beneath that complete header.
  const depth=edge?parseFloat(getComputedStyle(edge).height)||0:0;
  const clear=Math.max(view.top+depth,header?.getBoundingClientRect().bottom??view.top);
  const surface = element.closest<HTMLElement>('[data-sticky-surface]');
  if (!surface) return Math.min(view.bottom,clear);
  const start = parseFloat(surface.style.getPropertyValue('--sticky-fade-start')) || 0;
  const length = parseFloat(surface.style.getPropertyValue('--sticky-fade-length')) || 0;
  return Math.min(view.bottom, Math.max(clear, surface.getBoundingClientRect().top + start + length));
}
const clamp = (n: number) => Math.min(1,Math.max(0,n));
export function historyViewport(pane: HTMLElement, latest: boolean, entries: readonly (string|undefined)[] = []) {
  const measured=measureRead('history.viewport');
  const view = pane.getBoundingClientRect(), top = historyReadingTop(pane);
  const bottom=Math.max(top,view.bottom-historyComposerRoom(pane));
  const line = top + (bottom-top)*.2;
  let entry: string|undefined, from: number|undefined, to: number|undefined;
  // The primary list already owns its bounded mounted rows. Searching the
  // whole transcript also visits every nested tool list just to reject it.
  // Read live children rather than cache them: prepend/unmount is immediate.
  const primary=pane.querySelector?.<HTMLElement>('[data-history-body] > [data-virtual-list]');
  const nodes=primary?[...primary.children].filter((node):node is HTMLElement=>node instanceof HTMLElement
    &&(node.hasAttribute('data-history-row')||node.hasAttribute('data-index')))
    :pane.querySelectorAll<HTMLElement>('[data-history-row], [data-virtual-list] > [data-index]');
  for (const node of nodes) {
    if(!node.hasAttribute('data-history-row')&&node.closest?.('[data-history-row]'))continue;
    const rect = node.getBoundingClientRect();
    if (rect.height<1 || rect.bottom<=top || rect.top>=bottom || node.hasAttribute('data-history-space')) continue;
    const source = node.dataset.historyEntry ?? entries[Number(node.dataset.index)];
    if (source && (entry===undefined || rect.top<=line)) entry=source;
    let start = Number(node.dataset.historyStart), end = Number(node.dataset.historyEnd);
    for(const body of node.querySelectorAll<HTMLElement>('[data-history-text-start]')){
      const from=Number(body.dataset.historyTextStart),to=Number(body.dataset.historyTextEnd);
      if(Number.isFinite(from))start=Number.isFinite(start)?Math.min(start,from):from;
      if(Number.isFinite(to))end=Number.isFinite(end)?Math.max(end,to):to;
    }
    if (!Number.isFinite(start)||!Number.isFinite(end)||end<start) continue;
    const at=(y:number)=>start+(end-start)*clamp((y-rect.top)/rect.height);
    from ??= at(top);to=at(bottom);
  }
  const result={entry,from,to,tail:latest&&pane.scrollHeight-pane.clientHeight-pane.scrollTop<=1};
  measured();
  return result;
}

type Entries = readonly (string | undefined)[];
type ReadViewport = (latest: boolean, entries: Entries) => ReturnType<typeof historyViewport>;
type ViewportListener = (read: ReadViewport) => void;
type PendingView = {frame: number; task?: ReturnType<typeof setTimeout>; listeners: Set<ViewportListener>};
const pendingViews = new WeakMap<HTMLElement, PendingView>();

/** Share one live layout pass between the turn rail and scrollbar. Nothing
 * survives the callback, even when the next frame has the same scrollTop. */
export function historyViewportFrame(pane: HTMLElement, listener: ViewportListener) {
  const schedule = () => {
    const pending = pendingViews.get(pane);
    if (pending) {
      pending.listeners.add(listener);
      return;
    }
    const listeners = new Set([listener]);
    const sampleView = () => {
      pendingViews.delete(pane);
      let sample: {latest: boolean; entries: Entries; view: ReturnType<typeof historyViewport>} | undefined;
      const read: ReadViewport = (latest, entries) => {
        if (!sample || sample.latest !== latest || sample.entries !== entries)
          sample = {latest, entries, view: historyViewport(pane, latest, entries)};
        return sample.view;
      };
      for (const notify of listeners) notify(read);
    };
    // The virtualizer can write row sizes in this frame. Give the browser
    // a chance to lay them out before these passive indicators read them.
    // Anchoring and interactive scrolls still use historyViewport directly.
    const frame = requestAnimationFrame(() => {
      next.task = setTimeout(sampleView, 0);
    });
    const next: PendingView = {frame, listeners};
    pendingViews.set(pane, next);
  };
  const cancel = () => {
    const pending = pendingViews.get(pane);
    if (pending?.listeners.delete(listener) && !pending.listeners.size) {
      if (pending.task === undefined) cancelAnimationFrame(pending.frame);
      else clearTimeout(pending.task);
      pendingViews.delete(pane);
    }
  };
  return {schedule, cancel};
}
