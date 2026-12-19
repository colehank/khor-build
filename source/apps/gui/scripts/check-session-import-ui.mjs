import {checkSessionImport} from '../dev/lab/session-import-checks.mjs';
import assert from 'node:assert/strict';
import fs from 'node:fs/promises';
import path from 'node:path';
import {chromium} from 'playwright-core';
const base=new URL(process.env.IMPORT_BASE??'http://127.0.0.1:25000');
assert(['127.0.0.1','localhost','[::1]'].includes(base.hostname));
assert(process.env.CHECK_OUT,'CHECK_OUT names the private evidence directory');
const out=path.resolve(process.env.CHECK_OUT);await fs.mkdir(out,{recursive:true});
const browser=await chromium.launch({channel:'chrome',headless:true}),results=[];
for(const [index,width]of (process.env.IMPORT_WIDTHS??'1200,390,320').split(',').map(Number).entries()){
 results.push(await checkSessionImport(browser,{base:base.href,report:out,engine:'chromium',width,theme:index===2?'light':'dark'}));
}
await browser.close();await fs.writeFile(out+'/ui-results.json',JSON.stringify(results,null,2));console.log(JSON.stringify(results));if(results.some(result=>!result.passed))process.exitCode=1;
