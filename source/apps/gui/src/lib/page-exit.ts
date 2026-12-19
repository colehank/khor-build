// Android native pages share ONE process-wide proxy (ProxyController), so one
// app has at most one exit at a time. This broker owns that decision; it is
// deliberately independent of React and the API so the ordering can be
// tested without native handles.
//
// Switching is serialized and generation-guarded. A caller captures `epoch`
// before opening a native page; `allows(epoch, exit)` is false the moment a
// switch starts and stays false for the old epoch after the switch lands. A
// switch closes every live page before giving back the old borrow, then
// re-points persisted tabs; opening a page on a switched-out proxy is never a
// successful stale open.

export type PageExit = {
  /** DeviceRow.id, what persisted tab rows carry. */
  deviceId: string;
  /** DeviceRow.name (the network's channel name), what open_page borrows. */
  machine: string;
  /** DeviceRow.me: the page goes direct, no borrow and no proxy. */
  direct: boolean;
};

export type PageExitSnapshot = {
  /** The exit that is safe to use right now; null while switching or failed. */
  exit: PageExit | null;
  /** Bumped at the start of every real switch. */
  epoch: number;
  switching: boolean;
  /** Human-readable reason the last switch failed, cleared on next success. */
  error: string | null;
};

export type PageExitDeps = {
  /** Close every live native page and await their closes. */
  closePages: () => Promise<void>;
  /** Drop every open web borrow and await the drops. */
  dropBorrows: () => Promise<void>;
  /** Move every persisted page tab to the new device. */
  retargetTabs: (next: PageExit) => Promise<void>;
};

export function samePageExit(a: PageExit, b: PageExit): boolean {
  return a.deviceId === b.deviceId && a.machine === b.machine && a.direct === b.direct;
}

/** The exit a chosen machine row names. Direct passes machine="" on open_page,
 * but keeps its real name here so two rows can never compare equal by the
 * empty wire spelling. */
export function pageExitOf(device: { id: string; name: string; me: boolean }): PageExit {
  return { deviceId: device.id, machine: device.name, direct: device.me };
}

export type PageTabRef = { id: string; device: string; url: string; title: string; view?: string | null };
export type PageTabRetarget = { kind: "page" | "content"; id: string; deviceId: string; url: string; title: string; view?: string };

/** The tabs a single-exit switch must move, and how. Page-kind rows all move;
 * content-kind rows only where their view is a page. Rows already on the exit
 * are left alone (a second goTab would touch their order/time for nothing). */
export function planPageTabRetarget(
  next: PageExit,
  pageTabs: readonly PageTabRef[],
  contentTabs: readonly PageTabRef[],
): PageTabRetarget[] {
  const plan: PageTabRetarget[] = [];
  for (const t of pageTabs) {
    if (t.device === next.deviceId) continue;
    plan.push({ kind: "page", id: t.id, deviceId: next.deviceId, url: t.url, title: t.title, ...(t.view ? { view: t.view } : {}) });
  }
  for (const t of contentTabs) {
    if (t.view !== "page" || t.device === next.deviceId) continue;
    plan.push({ kind: "content", id: t.id, deviceId: next.deviceId, url: t.url, title: t.title, view: "page" });
  }
  return plan;
}

export class PageExitBroker {
  private state: PageExitSnapshot = { exit: null, epoch: 0, switching: false, error: null };
  private readonly listeners = new Set<() => void>();
  private queue: Promise<void> = Promise.resolve();

  constructor(private readonly deps: PageExitDeps) {}

  getSnapshot = (): PageExitSnapshot => this.state;

  subscribe = (listener: () => void): (() => void) => {
    this.listeners.add(listener);
    return () => { this.listeners.delete(listener); };
  };

  /** True only for the exit and generation that are current and settled. */
  allows(epoch: number, exit: PageExit): boolean {
    const s = this.state;
    return !s.switching && s.exit !== null && s.epoch === epoch && samePageExit(s.exit, exit);
  }

  /** Serialized switch. Repeating the current settled exit is a no-op. */
  switchTo(next: PageExit): Promise<void> {
    const run = this.queue.then(() => this.run(next));
    this.queue = run.catch(() => {});
    return run;
  }

  private publish(next: PageExitSnapshot): void {
    this.state = next;
    for (const listener of [...this.listeners]) listener();
  }

  private async run(next: PageExit): Promise<void> {
    if (!this.state.switching && this.state.error === null && this.state.exit && samePageExit(this.state.exit, next)) return;
    const epoch = this.state.epoch + 1;
    // Publishing "no exit" before any cleanup is deliberate: callers that
    // captured the previous epoch are stale from this instant onward.
    this.publish({ exit: null, epoch, switching: true, error: null });
    try {
      await this.deps.closePages();
      await this.deps.dropBorrows();
      await this.deps.retargetTabs(next);
      this.publish({ exit: next, epoch, switching: false, error: null });
    } catch (failure) {
      const error = failure instanceof Error ? failure.message : String(failure);
      this.publish({ exit: null, epoch, switching: false, error });
      throw failure;
    }
  }
}
