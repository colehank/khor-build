/** One coordinate contract for the turn rail, source scrollbar and reading
 * anchors. Loading space and hidden rows never count as conversation text. */
export function historyComposerRoom(element: HTMLElement): number {
  const screen=element.closest<HTMLElement>('[data-session-screen]')??element.closest<HTMLElement>('[data-chat-surface]');
  return Math.max(0,parseFloat(screen?.style?.getPropertyValue('--chat-composer-room')??'')||0);
}
export function historyReadingTop(element: HTMLElement): number {
  const view = element.getBoundingClientRect();
  const header=element.closest<HTMLElement>('[data-session-screen]')?.querySelector<HTMLElement>(':scope > [data-session-header][data-band-material=glass]');
  const clear=Math.max(view.top,header?.getBoundingClientRect().bottom??view.top);
  const surface = element.closest<HTMLElement>('[data-sticky-surface]');
  if (!surface) return Math.min(view.bottom,clear);
  const start = parseFloat(surface.style.getPropertyValue('--sticky-fade-start')) || 0;
  const length = parseFloat(surface.style.getPropertyValue('--sticky-fade-length')) || 0;
  return Math.min(view.bottom, Math.max(clear, surface.getBoundingClientRect().top + start + length));
}
const clamp = (n: number) => Math.min(1,Math.max(0,n));
export function historyViewport(pane: HTMLElement, latest: boolean, entries: readonly (string|undefined)[] = []) {
  const view = pane.getBoundingClientRect(), top = historyReadingTop(pane);
  const bottom=Math.max(top,view.bottom-historyComposerRoom(pane));
  const line = top + (bottom-top)*.2;
  let entry: string|undefined, from: number|undefined, to: number|undefined;
  for (const node of pane.querySelectorAll<HTMLElement>('[data-history-row], [data-virtual-list] > [data-index]')) {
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
  return {entry,from,to,tail:latest&&pane.scrollHeight-pane.clientHeight-pane.scrollTop<=1};
}
