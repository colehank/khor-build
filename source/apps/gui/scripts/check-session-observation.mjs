import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import ts from 'typescript';
import {historyReadAuthorityChanged} from '../src/lib/history-read-retry.ts';
const path = new URL('../src/views/DetailPane.tsx', import.meta.url);
const source = readFileSync(path, 'utf8');
const file = ts.createSourceFile(path.pathname, source, ts.ScriptTarget.Latest, true, ts.ScriptKind.TSX);
assert.equal(file.parseDiagnostics.length, 0, 'real detail view has valid TSX syntax');
const declaration = file.statements.find(node => ts.isFunctionDeclaration(node) && node.name?.text === 'ObservedSession');
assert(declaration, 'real observation component exists');
const compiled = ts.transpile(declaration.getText(file).replace(/^export /,''), { target: ts.ScriptTarget.ES2022, jsx: ts.JsxEmit.React });

const terminalDeclaration = file.statements.flatMap(node => ts.isVariableStatement(node) ? [...node.declarationList.declarations] : [])
  .find(node => node.name.getText(file) === 'isTerminal');
assert(terminalDeclaration?.initializer);
const terminalSource = ts.transpile(`const isTerminal = ${terminalDeclaration.initializer.getText(file)};`, { target: ts.ScriptTarget.ES2022 });
const isTerminal = Function(terminalSource + '\nreturn isTerminal;')();

const observedDeclaration = file.statements.flatMap(node => ts.isVariableStatement(node) ? [...node.declarationList.declarations] : [])
  .find(node => node.name.getText(file) === 'isObserved');
assert(observedDeclaration?.initializer);
const observedSource = ts.transpile(`const isObserved = ${observedDeclaration.initializer.getText(file)};`, {target: ts.ScriptTarget.ES2022});
const isObserved = Function(observedSource + '\nreturn isObserved;')();
const statusPath = new URL('../src/components/StatusWord.tsx', import.meta.url);
const statusFile = ts.createSourceFile(statusPath.pathname, readFileSync(statusPath, 'utf8'), ts.ScriptTarget.Latest, true, ts.ScriptKind.TSX);
const statusDeclaration = statusFile.statements.find(node => ts.isFunctionDeclaration(node) && node.name?.text === 'StatusWord');
assert(statusDeclaration);
const statusSource = ts.transpile(statusDeclaration.getText(statusFile).replace(/^export /, ''), {target: ts.ScriptTarget.ES2022, jsx: ts.JsxEmit.React});
const StatusWord = Function('React', 'cn', 'word', statusSource + '\nreturn StatusWord;')(
  {createElement: (type, props, ...children) => ({type, props: props ?? {}, children})},
  (...classes) => classes.filter(Boolean).join(' '), key => key === null ? 'Unknown execution' : key,
);
const wordsPath = new URL('../src/words.ts', import.meta.url);
const wordsFile = ts.createSourceFile(wordsPath.pathname, readFileSync(wordsPath, 'utf8'), ts.ScriptTarget.Latest, true, ts.ScriptKind.TS);
const wordDeclaration = wordsFile.statements.find(node => ts.isFunctionDeclaration(node) && node.name?.text === 'word');
assert(wordDeclaration);
const wordSource = ts.transpile(wordDeclaration.getText(wordsFile).replace(/^export /, ''), {target: ts.ScriptTarget.ES2022});
const executionWord = Function('gui', 'state', wordSource + '\nreturn word;')(
  {session_state_unknown: 'Unknown execution', thread_unbound: 'Unbound thread'}, {busy: 'Busy'},
);
const workspacePath = new URL('../src/views/WorkspacePane.tsx', import.meta.url);
const workspaceFile = ts.createSourceFile(workspacePath.pathname, readFileSync(workspacePath, 'utf8'), ts.ScriptTarget.Latest, true, ts.ScriptKind.TSX);
let busyEffect;
function findBusyEffect(node) {
  if (ts.isCallExpression(node) && node.expression.getText(workspaceFile) === 'useEffect') {
    const callback = node.arguments[0];
    if (callback?.getText(workspaceFile).includes('said.current') && callback.getText(workspaceFile).includes('setGitAt')) busyEffect = callback;
  }
  ts.forEachChild(node, findBusyEffect);
}
findBusyEffect(workspaceFile); assert(busyEffect, 'real workspace refresh effect exists');
const busySource = ts.transpile(`const effect = ${busyEffect.getText(workspaceFile)};`, {target: ts.ScriptTarget.ES2022});
const importPath = new URL('../src/lib/session-import-source.ts', import.meta.url);
const importSource = ts.createSourceFile(importPath.pathname, readFileSync(importPath, 'utf8'), ts.ScriptTarget.Latest, true, ts.ScriptKind.TSX);
const markDeclaration = importSource.statements.find(node => ts.isFunctionDeclaration(node) && node.name?.text === 'readImportCatalog');
assert(markDeclaration);
const markSource = ts.transpile(markDeclaration.getText(importSource).replace(/^export /,''), {target: ts.ScriptTarget.ES2022});
const catalogFrom = (home,reply)=>Function('gui','sessionImport',markSource + '\nreturn readImportCatalog;')({import_source_changed:'source changed'},async()=>reply)(home);

const deferred = () => {
  let resolve, reject;
  const promise = new Promise((yes, no) => { resolve = yes; reject = no; });
  return { promise, resolve, reject };
};
const flush = () => new Promise(resolve => setImmediate(resolve));
function fixture(row = {}, preview = false) {
  const values = [], dependencies = [], cleanups = [], effects = [], requests = [], calls = [];
  let stateIndex = 0, effectIndex = 0, updates = 0, serial=0, follows=0;
  const timers=new Map(), previews=[];
  const previewSource=preview?{home:"local",agent:"custom-acp-agent",native:"native-id"}:undefined;
  let currentRow = {id: 'tui/session', home: 'local', content_locator: 'locator:local', word: 'idle', category: 'custom-acp-agent', ...row};
  const bindings = {
    window: new EventTarget(), historyReadAuthorityChanged,
    isImportApplying:()=>false,
    sessionImport:async(home,action)=>{
      previews.push([home,action]);
      return {kind:'previewed',home,id:currentRow.id,locator:currentRow.content_locator};
    },
    document:{hidden:false},
    setTimeout:run=>{const key=++serial;timers.set(key,run);return key;},
    clearTimeout:key=>timers.delete(key),
    followObservation:async()=>{follows++;return {kind:'observed',changed:false};},
    useRef(initial) {
      const index = stateIndex++;
      return values[index] ??= {current:initial};
    },
    useState(initial) {
      const index = stateIndex++;
      if (!(index in values)) values[index] = initial;
      return [values[index], next => { values[index] = typeof next === 'function' ? next(values[index]) : next; updates++; }];
    },
    useEffect(callback, next) {
      const index = effectIndex++;
      if (!dependencies[index] || next.some((value, n) => value !== dependencies[index][n])) {
        cleanups[index]?.();
        dependencies[index] = next;
        effects.push(() => { cleanups[index] = callback(); });
      }
    },
    fetchSessionContent(...args) {
      calls.push(args);
      const request = deferred(); requests.push(request); return request.promise;
    },
    React: {
      Fragment: Symbol('fragment'),
      createElement: (type, props, ...children) => ({ type, props: props ?? {}, children }),
    },
    ChatView: 'real-chat-view', StatusWord: 'status-word', Button: 'button', EmptyState:'empty-state', ConversationComposer:'composer', ConversationState:'composer-state',
    gui: new Proxy({}, { get: (_, name) => name }),
  };
  const component = Function(...Object.keys(bindings), compiled + '\nreturn ObservedSession;')(...Object.values(bindings));
  return {
    dispatch: type => bindings.window.dispatchEvent(new Event('khor:read-authority-'+type)),
    requests, calls, previews, updates: () => updates, follows:()=>follows,
    async tick(){const next=timers.entries().next().value;if(next){timers.delete(next[0]);await next[1]();}},
    timers:()=>timers.size,
    updateRow: next => { currentRow = {...currentRow, ...next}; },
    render() {
      stateIndex = 0; effectIndex = 0;
      const result = component({ row: currentRow, preview, previewSource });
      for (const effect of effects.splice(0)) effect();
      return result;
    },
    dispose() { for (const cleanup of cleanups) cleanup?.(); },
  };
}
function findElement(node, predicate) {
  if (!node || typeof node !== 'object') return null;
  if (Array.isArray(node)) {
    for (const child of node) {
      const found = findElement(child, predicate);
      if (found) return found;
    }
    return null;
  }
  if (predicate(node)) return node;
  return findElement(node.children, predicate)??findElement(node.props?.actions,predicate)??findElement(node.props?.retry,predicate);
}
const findReader = node => findElement(node, child => child.type === 'real-chat-view');
const findButton = node => findElement(node, child => child.type === 'button');
const cases = [
  ['metadata owner changes preserve the actual parent observation mount', async () => {
    const keys = [];
    let viewKeyExpression;
    function visit(node) {
      if(ts.isVariableDeclaration(node)&&node.name.getText(file)==='viewKey')viewKeyExpression=node.initializer.getText(file);
      if ((ts.isJsxSelfClosingElement(node) || ts.isJsxOpeningElement(node)) && node.tagName.getText(file) === 'ObservedSession') {
        const attribute = node.attributes.properties.find(item => ts.isJsxAttribute(item) && item.name.getText(file) === 'key');
        assert(attribute?.initializer && ts.isJsxExpression(attribute.initializer) && attribute.initializer.expression);
        const expression = ts.transpile(`const key = ${attribute.initializer.expression.getText(file)};`, { target: ts.ScriptTarget.ES2022 });
        keys.push(Function('row','viewKey', expression + '\nreturn key;'));
      }
      ts.forEachChild(node, visit);
    }
    visit(file); assert(keys.length >= 2, 'every real parent observation branch is checked');
    assert(viewKeyExpression);
    const viewKey=Function('row','rejoined',ts.transpile(`const value=${viewKeyExpression};`,{target:ts.ScriptTarget.ES2022})+'\nreturn value;');
    for (const readKey of keys) {
      const key=row=>readKey(row,viewKey(row,{id:'',generation:0}));
      const row = {id:'observe/one',content_locator:'same-source',home:'content-home',observation_owner:'owner-a'};
      assert.equal(key(row), key({...row,observation_owner:'owner-b'}), 'metadata owner must not remount the reader');
      assert.notEqual(key(row), key({...row,id:'observe/two'}), 'different views keep separate component identities');
    }
  }],
  ['journal capture scope is distinct from execution and keeps the real read-only reader', async () => {
    const f=fixture({word:null,kind:'observe',can_control:false});
    f.render();
    f.requests[0].resolve({kind: 'available', binding: 'binding:local',following:true,capture:{opening:'resume',gaps:2}});
    await flush();
    const tree=f.render();
    const reader = findReader(tree);
    const detail=reader.props.readOnlyDetail;
    const header = findElement(detail, child => child.props?.['data-history-capture']);
    assert(findElement(detail, child => child.children?.includes('session_observation_note')), 'observation explanation is passed into the composer');
    assert.equal(findElement(tree, child => child.props?.['data-history-capture']),null,'capture metadata does not consume a transcript header');
    assert.equal(header.props['data-history-capture'],true);
    assert.equal(header.children[0],'history_capture_scope');
    assert.equal(header.children.length,1,'the header does not freeze a once-queried interval count as a current total');
    assert.equal(reader.type,'real-chat-view');
    assert.equal(reader.props.still,true);
    assert.equal(reader.props.watch,true);
    assert.equal(reader.props.binding,'binding:local');
    f.render(); assert.equal(f.calls.length,1,'scope does not create another polling owner');
    f.dispose();
  }],
  ['workspace refresh requires a known busy-to-finished transition', async () => {
    const said = {current: new Map()}; let refreshes = 0;
    const run = word => Function('mine', 'said', 'setGitAt', busySource + '\neffect();')(
      [{id: 'session', word}], said, change => { refreshes = change(refreshes); },
    );
    run('busy'); run(null); assert.equal(refreshes, 0);
    run('idle'); assert.equal(refreshes, 0);
    run('busy'); run('done'); assert.equal(refreshes, 1);
    run('done'); assert.equal(refreshes, 1);
  }],
  ['missing execution never becomes an idle or unbound-thread word', async () => {
    assert.equal(executionWord(null), 'Unknown execution'); assert.equal(executionWord(''), 'Unknown execution');
    assert.equal(executionWord('busy'), 'Busy');
  }],
  ['an observation role is neutral text and never an execution word', async () => {
    const role = StatusWord({word: null, absent: 'Read-only record'});
    assert.equal(role.props['data-status-word'], undefined);
    assert.equal(role.props['data-status-unavailable'], true);
    assert.deepEqual(role.children, ['Read-only record']);
    const execution = StatusWord({word: 'busy', absent: 'Read-only record'});
    assert.equal(execution.props['data-status-word'], 'busy');
  }],
  ['displayed shell form never grants an outside agent input', async () => {
    const outside = {kind: 'shell', mux: true, attachable: true, can_control: false, dead: false, ended: null};
    assert.equal(isTerminal(outside), false); assert.equal(isObserved(outside), true);
    assert.equal(isObserved({...outside, can_control: true}), false);
    assert.equal(isObserved({...outside, dead: true, ended: {kind: 'exit', code: 0}}), false);
    assert.equal(isObserved({...outside, dead: true, ended: null}), false, 'remote death does not depend on local ending metadata');
    assert.equal(isTerminal({...outside, can_control: true, dead: true}), false, 'a dead mux cannot admit a new terminal');
    assert.equal(isObserved({kind: 'observe', can_control: true}), true);
  }],
  ['source-owned ACP catalogs never apply to another execution home', async () => {
    const value={home:'A',agents:[],rows:[]};
    assert.equal(await catalogFrom('A',{kind:'catalog',value}),value);
    for(const home of ['B',null,undefined])await assert.rejects(catalogFrom('A',{kind:'catalog',value:{...value,home}}),/source changed/);
    await assert.rejects(catalogFrom('A',{kind:'imported',home:'A',id:'one',intent:'import'}),/source changed/);
  }],
  ['foreign agent multiplexers cannot bypass read-only routing', async () => {
    assert.equal(isTerminal({kind: 'tui', mux: true, attachable: true, can_control: false}), false);
    assert.equal(isTerminal({kind: 'gui', mux: true, attachable: true, can_control: false}), false);
    const ownGui = {kind: 'gui', mux: true, attachable: true, can_control: true};
    assert.equal(isTerminal(ownGui), false); assert.equal(isObserved(ownGui), false);
    assert.equal(isTerminal({kind: 'observe', mux: true, attachable: true, can_control: true}), false);
    assert.equal(isTerminal({kind: 'tui', mux: true, attachable: true, can_control: true}), true);
    assert.equal(isTerminal({kind: 'shell', mux: true, attachable: true, can_control: true}), true);
  }],
  ['content opens from its canonical locator while metadata owner stays offline', async () => {
    const f = fixture({id: 'observe/source', kind: 'observe', observation_owner: 'offline-owner', home: 'content-home', content_locator:'locator:content-home'});
    f.render(); assert.deepEqual(f.calls, [['observe/source', 'locator:content-home']]);
    f.requests[0].resolve({kind:'available',binding:'binding:content-home',following:true}); await flush();
    const view = findReader(f.render()); assert.equal(view.props.machine, 'content-home'); assert.equal(view.props.home, 'content-home');
    assert.equal(view.props.binding,'binding:content-home');
  }],
  ['metadata owner changes do not replace a still-valid canonical source binding', async () => {
    const f = fixture({id:'observe/source', observation_owner:'first-owner'});
    f.render(); f.requests[0].resolve({kind:'available',binding:'binding:original-source',following:true}); await flush();
    assert(findReader(f.render()));
    f.updateRow({observation_owner:'second-offline-owner'});
    const view = findReader(f.render()); assert(view);
    assert.equal(view.props.binding,'binding:original-source'); assert.equal(f.calls.length,1); f.dispose();
  }],
  ['any registered agent routes by actual readable source, never by vendor', async () => {
    const f = fixture();
    assert.equal(f.render().props['data-session-content'], 'loading');
    f.requests[0].resolve({kind: 'available', binding: 'binding:local', following: true}); await flush();
    const view = findReader(f.render()); assert(view); assert.equal(view.props.still, true);
    assert.equal(view.props.category, 'custom-acp-agent'); assert.equal(view.props.watch, true); assert.deepEqual(f.calls, [['tui/session', 'locator:local']]);
  }],
  ['a live preview refreshes only its own source without saving or taking execution',async()=>{
    const f=fixture({},true);f.render();f.requests[0].resolve({kind:'available',binding:'preview-bound',following:true,read_refresh:true});await flush();
    const view=findReader(f.render());assert.equal(view.props.still,true);assert.equal(view.props.watch,true);assert.equal(view.props.hideComposer,true);
    const tick=f.tick();await flush();
    assert.deepEqual(f.previews,[['local',{kind:'preview',agent:'custom-acp-agent',native_id:'native-id'}]]);
    assert.equal(f.follows(),0);
    f.requests[1].resolve({kind:'available',binding:'new-preview',following:true,read_refresh:true});await tick;
    assert.equal(findReader(f.render()).props.binding,'new-preview');f.dispose();assert.equal(f.timers(),0);
  }],
  ['a static preview does not poll, follow or send',async()=>{
    const f=fixture({},true);f.render();f.requests[0].resolve({kind:'available',binding:'static',following:false});await flush();
    const view=findReader(f.render());assert.equal(view.props.watch,false);assert.equal(view.props.hideComposer,true);
    assert.equal(f.timers(),0);assert.equal(f.follows(),0);assert.deepEqual(f.previews,[]);f.dispose();
  }],
  ['snapshot source renders existing content without claiming a follow capability', async () => {
    const f = fixture(); f.render(); f.requests[0].resolve({kind: 'available', binding: 'binding:local', following: false}); await flush();
    assert.equal(findReader(f.render()).props.watch, false);
  }],
  ['source unavailable is explicit and retry rechecks only this opened session', async () => {
    const f = fixture(); f.render(); f.requests[0].resolve({kind: 'unavailable', reason: 'no_source'}); await flush();
    const view = f.render(); assert.equal(view.props['data-session-content'], 'unavailable');
    findButton(view).props.onClick(); f.render(); assert.equal(f.requests.length, 2); assert.equal(f.calls[1][0], 'tui/session');
    f.dispose(); f.requests[1].resolve({kind: 'available', binding: 'binding:local', following: true});
  }],
  ['remote home is sent intact and cannot fall through to local file guessing', async () => {
    const f = fixture({source: {machine: 'metadata-peer'}, home: 'Remote Device', content_locator:'locator:remote-device'}); f.render();
    assert.deepEqual(f.calls, [['tui/session', 'locator:remote-device']]);
    f.requests[0].resolve({kind: 'unavailable', reason: 'remote_not_connected'}); await flush();
    assert.equal(f.render().props['data-session-content'], 'unavailable');
  }],
  ['same ID changing home cannot reuse a previous readable capability', async () => {
    const f = fixture(); f.render(); f.requests[0].resolve({kind: 'available', binding: 'binding:local', following: true}); await flush();
    assert(findReader(f.render()));
    f.updateRow({source: {machine: 'new-metadata-owner'}, home: 'New Home', content_locator:'locator:new-home'});
    assert.equal(f.render().props['data-session-content'], 'loading');
    assert.deepEqual(f.calls.at(-1), ['tui/session', 'locator:new-home']);
    f.dispose(); f.requests.at(-1).resolve({kind: 'unavailable', reason: 'remote_not_connected'});
  }],
  ['a missing locator never falls through to metadata owner or local source guessing', async () => {
    const f=fixture({content_locator:null,observation_owner:'other-owner',home:'other-home'});
    f.render(); const view=f.render(); assert.equal(view.props['data-session-content'],'unavailable');
    assert.equal(f.calls.length,0); f.dispose();
  }],
  ['same view changing source rejects the old late result before opening history', async () => {
    const f=fixture(); f.render();
    f.updateRow({content_locator:'locator:next-source',home:'Next Source'}); f.render();
    f.requests[0].resolve({kind:'available',binding:'binding:stale',following:true}); await flush();
    assert.equal(f.render().props['data-session-content'],'loading');
    f.requests[1].resolve({kind:'available',binding:'binding:next-source',following:true}); await flush();
    assert.equal(findReader(f.render()).props.binding, 'binding:next-source'); f.dispose();
  }],
  ['leaving during probe rejects late state without starting live control', async () => {
    const f = fixture(); f.render(); f.dispose(); const updates = f.updates();
    f.requests[0].resolve({kind: 'available', binding: 'binding:local', following: true}); await flush(); assert.equal(f.updates(), updates);
  }],
  ['metadata-only updates reach the same bound reader without another writer',async()=>{
    const f=fixture({kind:'observe',can_control:false});f.render();
    f.requests[0].resolve({kind:'available',binding:'same',following:true,read_refresh:true,configuration:{settings:{model:'first'},sources:{model:'acp'}}});await flush();
    assert.equal(findReader(f.render()).props.reportedConfiguration.settings.model,'first');
    const tick=f.tick();await flush();assert.equal(f.follows(),1);assert.equal(f.requests.length,2);
    f.requests[1].resolve({kind:'available',binding:'same',following:true,read_refresh:true,configuration:{settings:{model:'second'},sources:{model:'acp'}}});await tick;
    const reader=findReader(f.render());assert.equal(reader.props.binding,'same');assert.equal(reader.props.reportedConfiguration.settings.model,'second');f.dispose();
  }],
  ['recorded configuration refreshes without sending an ACP follow operation',async()=>{
    const f=fixture({can_control:false});f.render();
    f.requests[0].resolve({kind:'available',binding:'native',following:true,configuration:{settings:{model:'recorded'},sources:{model:'recorded'}}});await flush();f.render();
    const tick=f.tick();await flush();assert.equal(f.follows(),0);assert.equal(f.requests.length,2);
    f.requests[1].reject(Error('temporary metadata error'));await tick;
    assert.equal(findReader(f.render()).props.reportedConfiguration.settings.model,'recorded','last good configuration survives a failed refresh');f.dispose();
  }],
  ['a revoked observation cannot publish its late answer and needs fresh authority', async () => {
    const f = fixture();
    f.render(); f.dispatch('changed');
    f.requests[0].resolve({kind:'available',binding:'retired',following:true}); await flush();
    assert(!findReader(f.render())); assert.equal(f.requests.length,1);
    f.dispatch('refreshed'); f.render();
    assert.equal(f.requests.length,2);
    f.requests[1].resolve({kind:'available',binding:'new',following:true}); await flush();
    assert.equal(findReader(f.render()).props.binding,'new');
    const tick=f.tick(); await flush();
    f.requests[2].reject(Object.assign(new Error('access changed'),{status:403})); await tick;
    assert(!findReader(f.render())); assert.equal(f.timers(),0);
    f.dispose();
    const updates=f.updates(); f.dispatch('refreshed'); assert.equal(f.updates(),updates);
  }],
  ['query failure is visible and remains retryable', async () => {
    const f = fixture(); f.render(); f.requests[0].reject(new Error('home unavailable')); await flush();
    const view = f.render(); assert.equal(view.props['data-session-content'], 'failed'); assert(findButton(view));
  }],
];
for (const [name, run] of cases) { await run(); console.log('PASS', name); }
console.log(`${cases.length}/${cases.length} observation callback checks passed`);
