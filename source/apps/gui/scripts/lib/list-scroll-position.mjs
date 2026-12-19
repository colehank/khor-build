// Self-contained DOM predicates are also serialized into the browser by Playwright.
export function listAtHome() {
  const port = document.querySelector('[data-pane-body]');
  const group = port?.querySelector('[data-side-group="pin"]');
  if (!port || !group || document.activeElement !== group || port.scrollTop !== 0) return false;
  const view = port.getBoundingClientRect();
  const bounds = group.getBoundingClientRect();
  const style = getComputedStyle(port);
  return bounds.top >= view.top + (Number.parseFloat(style.scrollPaddingTop) || 0)
    && bounds.bottom <= view.bottom - (Number.parseFloat(style.scrollPaddingBottom) || 0);
}

export function listFocusVisible({row, group}) {
  const port = document.querySelector('[data-pane-body]');
  const target = document.activeElement;
  if (!port || !target || row !== undefined && target.closest('[data-side-row]')?.getAttribute('data-side-row') !== row
    || group !== undefined && target.getAttribute('data-side-group') !== group) return false;
  const view = port.getBoundingClientRect();
  const bounds = target.getBoundingClientRect();
  const style = getComputedStyle(port);
  return bounds.top >= view.top + (Number.parseFloat(style.scrollPaddingTop) || 0)
    && bounds.bottom <= view.bottom - (Number.parseFloat(style.scrollPaddingBottom) || 0);
}

export function listReadingAt({top, after}) {
  const port = document.querySelector('[data-pane-body]');
  if (!port || Math.abs(port.scrollTop - top) >= 2) return false;
  const view = port.getBoundingClientRect();
  const row = [...port.querySelectorAll('[data-side-row]')].find(row => {
    const bounds = row.getBoundingClientRect();
    return bounds.bottom > view.top && bounds.top < view.bottom;
  });
  if (!row || !(Number(row.dataset.sideRow.split('-').at(-1)) > after)) return false;
  return {id: row.dataset.sideRow, offset: row.getBoundingClientRect().top - view.top};
}
