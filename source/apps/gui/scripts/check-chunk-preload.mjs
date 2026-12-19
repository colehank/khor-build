// Exercises the exact helper used by the production HTML plugin; no Vite build.
import assert from 'node:assert/strict';
import {readFileSync} from 'node:fs';
import {startupPreloads} from "./chunk-preload.mjs";
const chunk = (fileName, {entry = false, imports = [], dynamic = [], modules = ['/src/view.tsx']} = {}) =>
  ({type: 'chunk', fileName, isEntry: entry, imports, dynamicImports: dynamic, moduleIds: modules});
const asset = fileName => ({type: 'asset', fileName});
const file = name => `assets/${name}.js`;
const entry = file('entry'), shell = file('shell'), shared = file('shared'), terminal = file('terminal'), office = file('office');
const bundle = {
  [terminal]: chunk(terminal, {imports: [shared]}),
  [shared]: chunk(shared, {imports: [shell]}), // Cyclic static graph must terminate.
  [entry]: chunk(entry, {entry: true, imports: [shell], dynamic: [terminal, office]}),
  [shell]: chunk(shell, {imports: [shared, 'external:module']}),
  [office]: chunk(office, {modules: ['/node_modules/@silurus/ooxml/dist/index.js']}),
  worker: asset(file('render-worker-x')),
  wasm: asset('assets/docx_parser_bg-abc.wasm'),
  css: asset('assets/app.css'),
};
const before = structuredClone(bundle);
const {links, office: warm} = startupPreloads(bundle);
assert.deepEqual(bundle, before, 'preload selection must not mutate Rollup output');
assert.equal(links.length, 3, 'every non-Office non-entry chunk remains in the head');
assert.ok(links.some(link => link === `<link rel="modulepreload" crossorigin href="/${shell}">`));
assert.ok(links.some(link => link === `<link rel="modulepreload" crossorigin href="/${shared}">`));
assert.ok(links.some(link => link === `<link rel="modulepreload" crossorigin href="/${terminal}" fetchpriority="low">`));
assert.deepEqual(warm, [
  {href: `/${office}`, rel: 'modulepreload', fetchPriority: 'low'},
  {href: `/${file('render-worker-x')}`, rel: 'modulepreload', fetchPriority: 'low'},
  {href: '/assets/docx_parser_bg-abc.wasm', rel: 'preload', as: 'fetch', fetchPriority: 'low'},
]);
// Every entry counts: settings/editor/menu pages can have their own first graph.
const second = startupPreloads({...bundle, second: chunk(file('second'), {entry: true, imports: [terminal, office]})});
assert.ok(second.links.some(link => link === `<link rel="modulepreload" crossorigin href="/${terminal}">`));
assert.equal(second.office[0].fetchPriority, undefined, 'a statically required Office chunk cannot be demoted');
assert.deepEqual(startupPreloads({}), {office: [], links: []});
assert.equal(startupPreloads({a: chunk('assets/a.js', {modules: []})}).links[0], '<link rel="modulepreload" crossorigin href="/assets/a.js" fetchpriority="low">');
const config = readFileSync(new URL('../vite.config.ts', import.meta.url), 'utf8');
assert.ok(config.includes('startupPreloads(bundle)'), 'production HTML must use the exercised selector');
assert.ok(config.includes('if (window.__KHOR_WINDOW_TRANSPORT__)'), 'Office warmup keeps its Windows-only condition');
assert.ok(config.includes('Object.assign(link, { crossOrigin: "anonymous" }, attrs);'), 'dynamic preloads keep credentials and apply their priority');
console.log('chunk preloads: static first graph, complete optional fetches, Office scope and priority passed');
