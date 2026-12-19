type LeaveGuard = ((proceed: () => void) => void) | null;

/** Admit the whole command once, against the current editor and intent. */
export class ShellNavigation {
  private generation = 0;
  private active = true;

  private readonly guard: () => LeaveGuard;

  constructor(guard: () => LeaveGuard) { this.guard = guard; }

  request = (proceed: (stillCurrent: () => boolean) => void): void => {
    if (!this.active) return;
    const owner = ++this.generation;
    let committed = false;
    const commit = () => {
      if (!this.active || committed || owner !== this.generation) return;
      committed = true;
      proceed(() => this.active && owner === this.generation);
    };
    const guard = this.guard();
    if (guard) guard(commit); else commit();
  };

  /** Capture intent before asynchronous lookup; never reclaim a newer page. */
  defer = (): ((proceed: () => void) => void) => {
    const owner = ++this.generation;
    return proceed => {
      if (!this.active || owner !== this.generation) return;
      this.request(proceed);
    };
  };

  activate(): void { this.active = true; }
  dispose(): void { this.active = false; this.generation++; }
}
