/** Keep every startup fetch needed by the Windows asset transport, while
 * leaving the entry's static graph ahead of renderers needed only later.
 * modulepreload parses/compiles as well as fetching; it is not fetch-only. */
export function startupPreloads(bundle) {
  const files = Object.values(bundle);
  const chunks = new Map(files.filter(file => file.type === 'chunk').map(file => [file.fileName, file]));
  const needed = new Set();
  const pending = files.filter(file => file.type === 'chunk' && file.isEntry).map(file => file.fileName);
  while (pending.length) {
    const name = pending.pop();
    if (needed.has(name)) continue;
    needed.add(name);
    for (const dependency of chunks.get(name)?.imports ?? []) pending.push(dependency);
  }
  const office = [], links = [];
  for (const file of files) {
    const href = `/${file.fileName}`;
    const priority = needed.has(file.fileName) ? {} : {fetchPriority: 'low'};
    if (file.type === 'chunk' && !file.isEntry) {
      if (file.moduleIds.length > 0 && file.moduleIds.every(id => id.includes('/@silurus/ooxml/'))) {
        office.push({href, rel: 'modulepreload', ...priority});
      } else {
        links.push(`<link rel="modulepreload" crossorigin href="${href}"${priority.fetchPriority ? ' fetchpriority="low"' : ''}>`);
      }
    } else if (/\/(docx|pptx|xlsx)_parser_bg-[\w-]+\.wasm$/.test(href)) {
      office.push({href, rel: 'preload', as: 'fetch', ...priority});
    } else if (/\/(render-worker-|(?:docx|pptx|xlsx)-source-worker-|pdf\.worker\.min-)/.test(href)) {
      office.push({href, rel: 'modulepreload', ...priority});
    }
  }
  return {office, links};
}
