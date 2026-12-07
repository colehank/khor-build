import assert from 'node:assert/strict';
import {build} from 'esbuild';
const output=await build({entryPoints:[new URL('../src/lib/paths.ts',import.meta.url).pathname],bundle:true,platform:'node',format:'esm',write:false});
const {splitAttachments,withAttachments,withNamedAttachments}=await import('data:text/javascript;base64,'+Buffer.from(output.outputFiles[0].text).toString('base64'));
const paths=['/preview/说明 文件.md','/preview/a"b.txt','~/Downloads/recording.mp4'];
for(const words of ['检查附件','']){
 for(const encode of [text=>withAttachments(text,paths),text=>withNamedAttachments(text,paths,'机器 "A"')])assert.deepEqual(splitAttachments(encode(words)),{words,paths});
}
for(const text of ['路径示例\n"/preview/file.md"','Attached files on invalid:\n"/preview/file.md"','Attached files on "机器":\n"relative.txt"','Attached files on "机器":\n"/preview/file.md"\n还有正文'])assert.deepEqual(splitAttachments(text),{words:text,paths:[]},'Only a complete, trailing attachment envelope is consumed');
assert.equal(withNamedAttachments('保留正文',[],'机器'),'保留正文');
console.log('Attachment prompt encodings and legacy tails pass');
