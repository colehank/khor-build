type Read = () => Promise<void>;

/** Keep one read across effect restarts. A fresh trigger can owe one follow-up. */
export function pollQueue() {
  let active = false;
  let next: Read | undefined;

  function poll(read: Read, followLatest = false) {
    if (active) {
      if (followLatest) next = read;
      return;
    }
    active = true;
    const settle = () => {
      const pending = next;
      next = undefined;
      active = false;
      if (pending) poll(pending);
    };
    void Promise.resolve().then(read).then(settle, settle);
  }

  return poll;
}
