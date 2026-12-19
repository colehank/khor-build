// Exercise the shipped cascade, including the SDK sheet injected at startup.
// Even an absent dialog can make otherwise local tab changes invalidate the
// whole document in WebView2. Check the costly forms separately from paint.
export function checkRelationalStyles() {
  const host = document.createElement('div');
  host.hidden = true;
  document.body.append(host);
  function requireStyle(ok, message) { if (!ok) throw new Error(message); }
  try {
    const actions = document.createElement('div');
    actions.className = 'lg-dialog-actions';
    host.append(actions);
    for (let n = 1; n <= 5; n++) {
      actions.append(document.createElement('button'));
      for (const child of actions.children) {
        requireStyle(getComputedStyle(child).flexGrow === (n < 3 ? '1' : '0'), 'dialog action width');
      }
    }
    const reader = document.createElement('div');
    reader.setAttribute('data-content-toolbar', 'file');
    reader.innerHTML = '<div data-content-scope></div><div data-content-location-layer><span></span><div data-content-reader-find></div><span></span></div>';
    host.append(reader);
    const siblings = reader.querySelectorAll('span,[data-content-scope]');
    requireStyle([...siblings].every(el => getComputedStyle(el).display === 'none'), 'find hides location');
    reader.querySelector('[data-content-reader-find]').remove();
    requireStyle([...siblings].every(el => getComputedStyle(el).display !== 'none'), 'location returns after find');
    const scroll = document.createElement('div');
    scroll.className = 'lg-scroll';
    scroll.dataset.soften = 'backdrop';
    scroll.innerHTML = '<div></div><i class="lg-scroll-edge"></i>';
    host.append(scroll);
    const fade = () => getComputedStyle(scroll.firstElementChild).getPropertyValue('--lg-edge-fade');
    const base = fade();
    scroll.lastElementChild.setAttribute('data-bar', '');
    const top = fade();
    scroll.setAttribute('data-foot', '');
    requireStyle(top !== base && top !== fade(), 'bar and footer fades');
    const broad = [];
    function visit(sheet) {
      for (const rule of sheet.cssRules) {
        const selector = rule.selectorText ?? '';
        if (selector.includes(':has(') && (
          selector.includes('group-has-data-') ||
          /:has\([^{}]*?\)\s*>\s*(?:\*|:first-child|:not\(\[data-content-reader-find\]\))(?=,|$)/.test(selector)
        )) broad.push(selector);
        if (rule.cssRules) visit(rule);
      }
    }
    for (const sheet of document.styleSheets) visit(sheet);
    requireStyle(!broad.length, 'Unbounded relational selectors: ' + broad.slice(0, 4).join(' | '));
  } finally {
    host.remove();
  }
}
