/** The diagram renderer owns one global Mermaid configuration and bounded
 * retained SVGs. Departed consumers release queued source immediately; an
 * already-running library render is allowed to finish, then discarded. */
type Mermaid = typeof import('mermaid')['default'];
export type MermaidTheme = Record<string, string | boolean>;
const MAX_ENTRIES = 64;
const MAX_PAYLOAD_BYTES = 8 * 1024 * 1024;
const drawn = new Map<string, {svg: string | null; bytes: number}>();
let payloadBytes = 0, sequence = 0, working = false;
let library: Promise<Mermaid> | null = null;
type Consumer = {signal: AbortSignal; resolve: (svg: string | null) => void; abort: () => void};
type Job = {key: string | null; code: string | null; theme: MermaidTheme | null; consumers: Set<Consumer>};
const pending = new Map<string, Job>();
const queued = new Set<Job>();

function retain(key: string, svg: string | null) {
  const previous = drawn.get(key);
  if (previous) {payloadBytes -= previous.bytes; drawn.delete(key);}
  // UTF-16 payload estimate includes source/theme keys and SVG, not DOM/GPU RSS.
  const bytes = 2 * (key.length + (svg?.length ?? 0));
  if (bytes > MAX_PAYLOAD_BYTES) return;
  drawn.set(key, {svg, bytes}); payloadBytes += bytes;
  while (drawn.size > MAX_ENTRIES || payloadBytes > MAX_PAYLOAD_BYTES) {
    const first = drawn.keys().next().value!;
    payloadBytes -= drawn.get(first)!.bytes; drawn.delete(first);
  }
}

/** Parsed markup never runs or fetches. Keep the existing strict SVG boundary. */
function scrub(svg: string): string {
  const doc = new DOMParser().parseFromString(svg, 'text/html');
  for (const el of doc.querySelectorAll("script, img, image, iframe, object, embed, audio, video, use[href^='http']")) el.remove();
  for (const el of doc.querySelectorAll('*')) for (const a of [...el.attributes]) {
    const v = a.value.trim();
    if (/^on/i.test(a.name) || (/(^|:)href$/i.test(a.name) && !v.startsWith('#')) || /^\s*javascript:/i.test(v)) el.removeAttribute(a.name);
  }
  return doc.body.innerHTML;
}

function retire(job: Job) {
  if (job.key !== null && pending.get(job.key) === job) pending.delete(job.key);
  queued.delete(job); job.key = null; job.code = null; job.theme = null;
}
function finish(job: Job, svg: string | null) {
  for (const consumer of job.consumers) {
    consumer.signal.removeEventListener('abort', consumer.abort);
    consumer.resolve(svg);
  }
  job.consumers.clear(); retire(job);
}
async function drain() {
  if (working) return;
  working = true;
  try {
    while (queued.size) {
      const job = queued.values().next().value!; queued.delete(job);
      let svg: string | null = null, loaded = false;
      try {
        library ??= import('mermaid').then(m => m.default).catch(error => {library = null; throw error;});
        const mermaid = await library; loaded = true;
        if (!job.consumers.size || job.key === null || job.code === null || job.theme === null) continue;
        const key = job.key;
        mermaid.initialize({startOnLoad: false, securityLevel: 'strict', theme: 'base', themeVariables: job.theme, layout: 'dagre'});
        const rendered = await mermaid.render(`khor-mermaid-${++sequence}`, job.code);
        if (job.consumers.size) {svg = scrub(rendered.svg); retain(key, svg);}
      } catch {
        if (loaded && job.consumers.size && job.key !== null) retain(job.key, null);
      } finally {finish(job, svg);}
      // Return control to input/paint between independent diagrams.
      if (queued.size) await new Promise<void>(resolve => setTimeout(resolve, 0));
    }
  } finally {working = false;}
}

export function renderMermaid(code: string, theme: MermaidTheme, signal: AbortSignal): Promise<string | null> {
  if (signal.aborted) return Promise.resolve(null);
  const key = `${JSON.stringify(theme)}\n${code}`, cached = drawn.get(key);
  if (cached) {drawn.delete(key); drawn.set(key, cached); return Promise.resolve(cached.svg);}
  let job = pending.get(key);
  if (!job) {job = {key, code, theme, consumers: new Set()}; pending.set(key, job); queued.add(job);}
  const owned = job;
  const result = new Promise<string | null>(resolve => {
    const consumer: Consumer = {signal, resolve, abort: () => {
      owned.consumers.delete(consumer); signal.removeEventListener('abort', consumer.abort); resolve(null);
      if (!owned.consumers.size) retire(owned);
    }};
    owned.consumers.add(consumer); signal.addEventListener('abort', consumer.abort, {once: true});
  });
  void drain(); return result;
}

/** Payload accounting for diagnostics; no source or SVG content leaves its owner. */
export function mermaidResources() {
  return {entries: drawn.size, payloadBytes, maxEntries: MAX_ENTRIES, maxPayloadBytes: MAX_PAYLOAD_BYTES, queued: queued.size, active: working};
}
