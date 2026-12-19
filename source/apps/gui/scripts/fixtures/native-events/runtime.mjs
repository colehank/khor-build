import assert from 'node:assert/strict';
import {createHash} from 'node:crypto';
import {readFileSync} from 'node:fs';

const upstream = new URL('./tauri-2.12.7/', import.meta.url);
const hashes = {
  'core.js': '71056442a732cca1f03572ccae96d68e16104c3a591c64de9618cd304e063070',
  'event-mod.rs': 'dad05d91113bb2c932318db93a2dcf534d995c49039cd24cc66463690c82d6d3',
  'event-init.js': '8946488895cc9879f2bf8fee98be454d0f21949b946c264b47d2a2fc84eb1df0',
  'manager-window.rs': '01afc333b4d626650a3e23cd526018bb6dd01e7dab8b45680b9f99404dc63b25',
  'manager-webview.rs': '3bfb8bba5dbd61d08ec5ff4ce2fa882997df78666b840a8f13b30aea2c2e7381',
};

export function nativeEventRuntime(gui) {
  const lock = JSON.parse(readFileSync(new URL('package-lock.json', gui)));
  assert.equal(lock.packages['node_modules/@tauri-apps/api'].version, '2.12.5', 'Review the native-event SDK contract on upgrade');
  const cargo = readFileSync(new URL('../../Cargo.lock', gui), 'utf8');
  assert.match(cargo, /\[\[package\]\]\nname = "tauri"\nversion = "2\.12\.7"\n/, 'Review the native-event runtime contract on upgrade');
  const event = readFileSync(new URL('node_modules/@tauri-apps/api/event.js', gui));
  assert.equal(createHash('sha256').update(event).digest('hex'), '4821bdb52d09bebc0deb56c613673dd07d0e6bae873d0b7b1ab3ab32c5db8f62', 'Use the genuine locked SDK, not an event mock');
  const coreApi = readFileSync(new URL('node_modules/@tauri-apps/api/core.js', gui));
  assert.equal(createHash('sha256').update(coreApi).digest('hex'), '956eba26ffeb23576f29f70813c272c2915722b3b19bf00f86718c335b313da0', 'Review the SDK core delegation on upgrade');
  const helperSdk = {
    'window.js': '917d8ff0642cb9df64d94e52ea9746a81bc6e81cd8d709dd55117e9742362211',
    'webview.js': '42e1130b1f5b23df1cddb2fd35317a1e4c9a6b7077f035acdd1e382d80f86493',
    'dpi.js': '988c1d81a96804e68403b925746f7eed1757527102750b0d9bad0891d50f28e7',
  };
  for (const [name, expected] of Object.entries(helperSdk)) {
    const actual = readFileSync(new URL(`node_modules/@tauri-apps/api/${name}`, gui));
    assert.equal(createHash('sha256').update(actual).digest('hex'), expected, `Review the genuine SDK ${name} helper semantics on upgrade`);
  }
  const sources = Object.fromEntries(Object.entries(hashes).map(([file, hash]) => {
    const content = readFileSync(new URL(file, upstream));
    assert.equal(createHash('sha256').update(content).digest('hex'), hash, file);
    return [file, content.toString()];
  }));
  // Review native dispatch when upgrading: a sibling browser changes
  // WindowContent delivery even though the App webview label is unchanged.
  assert.match(sources['manager-window.rs'], /EventTarget::Window \{ label \} \| EventTarget::WebviewWindow \{ label \}/);
  assert.match(sources['manager-window.rs'], /if window\.is_webview_window\(\) \{[\s\S]*?EventTarget::labeled\(window\.label\(\)\)/);
  assert.match(sources['manager-webview.rs'], /EventTarget::Webview \{ label \} \| EventTarget::WebviewWindow \{ label \}/);
  const literal = name => {
    const body = sources['event-mod.rs'].split(`fn ${name}(`)[1]?.split('\n}\n')[0];
    const match = body?.match(/format!\(\s*"([\s\S]*?)"\s*,?\s*\)/);
    assert(match && !match[1].includes('\\'), `Unsupported upstream Rust format string: ${name}`);
    return match[1].replaceAll('{{', '{').replaceAll('}}', '}');
  };
  const unlisten = literal('unlisten_js_script')
    .replaceAll('{listeners_object_name}', '__internal_unstable_listeners_object_id__')
    .replaceAll('{event_arg}', 'event').replaceAll('{event_id_arg}', 'eventId');
  const initialization = sources['event-init.js'].replace('__RAW_unregister_listener_function__', `(event, eventId) => ${unlisten}`);
  const dispatch = literal('event_initialization_script')
    .replaceAll('{function_name}', '__internal_unstable_listeners_function_id__')
    .replaceAll('{listeners}', '__internal_unstable_listeners_object_id__');
  const core = sources['core.js'].replace('__TEMPLATE_os_name__', '"ios"').replace('__TEMPLATE_protocol_scheme__', '"http"');
  // Only native IPC delivery is controlled. Core callback storage, promises, registry and SDK stay genuine.
  return `if (!new URL(location.href).searchParams.has('web')) {
    window.__TAURI_INTERNALS__ = {};
    window.__eventWire = {messages: [], native: new Map()};
    Object.defineProperty(window.__TAURI_INTERNALS__, 'ipc', {value: message => window.__eventWire.messages.push(message)});
    ${core}
    ${initialization}
    ${dispatch}
    window.__eventRegisterTemplate = ${JSON.stringify(literal('listen_js_script'))};
  }`;
}
