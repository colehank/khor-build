// Artifact/lifecycle protocol only. This does not measure a renderer or pass S5.
import assert from 'node:assert/strict';
import {mkdtemp,writeFile,rm} from 'node:fs/promises';
import {tmpdir} from 'node:os';
import {join} from 'node:path';
import {createHash} from 'node:crypto';
import {installGlisseObserver} from './installed-gui/glisse-comparison.mjs';
const dir=await mkdtemp(join(process.env.KHOR_TEST_TMP??tmpdir(),'khor-observer-'));
const before=globalThis.window;
try{
 const script=join(dir,'observer.js'),source='/* verified observation artifact */',events=[];
 await writeFile(script,source);globalThis.window={__khorPerformance:{stop(){events.push('stop')}}};
 const page={async evaluate(run){if(typeof run==='function')return run();events.push(run)}};
 await assert.rejects(installGlisseObserver(page,script,'wrong-hash'));assert.deepEqual(events,[],'unverified artifact cannot stop or execute anything');
 await installGlisseObserver(page,script,createHash('sha256').update(source).digest('hex'));
 assert.deepEqual(events,['stop',source],'retire the previous observer before evaluating the exact verified source');
 await assert.rejects(installGlisseObserver(page,'relative.js','hash'),/artifact/);
}finally{if(before===undefined)delete globalThis.window;else globalThis.window=before;await rm(dir,{recursive:true,force:true});}
console.log('PASS observer artifact hash and replacement lifecycle (not native performance)');
