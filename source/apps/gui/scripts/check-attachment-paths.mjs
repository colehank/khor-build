import assert from 'node:assert/strict';
import {build} from 'esbuild';
const output=await build({entryPoints:[new URL('../src/lib/paths.ts',import.meta.url).pathname],bundle:true,platform:'node',format:'esm',write:false});
const {splitAttachments,withAttachments,withNamedAttachments,directoryOf}=await import('data:text/javascript;base64,'+Buffer.from(output.outputFiles[0].text).toString('base64'));
const paths=['/preview/说明 文件.md','/preview/a"b.txt','~/Downloads/recording.mp4'];
for(const words of ['检查附件','']){
 for(const encode of [text=>withAttachments(text,paths),text=>withNamedAttachments(text,paths,'机器 "A"')])assert.deepEqual(splitAttachments(encode(words)),{words,paths});
}
for(const text of ['路径示例\n"/preview/file.md"','Attached files on invalid:\n"/preview/file.md"','Attached files on "机器":\n"relative.txt"','Attached files on "机器":\n"/preview/file.md"\n还有正文'])assert.deepEqual(splitAttachments(text),{words:text,paths:[]},'Only a complete, trailing attachment envelope is consumed');
assert.equal(withNamedAttachments('保留正文',[],'机器'),'保留正文');
// Ordinary history rows must not pay for JSON decoding or its exceptions.
const plain = [
  'Message with /usr/bin and user@example.test',
  '第一行\n' + 'long text '.repeat(400) + 'end\n  ',
  'User quoted a path\n"/preview/docs"',
  'Attached files on "machine":\ntrailing prose',
];
const parse = JSON.parse;
let decodes = 0;
let parsed;
try {
  JSON.parse = (...args) => { decodes++; return parse(...args); };
  parsed = plain.map(splitAttachments);
} finally {
  JSON.parse = parse;
}
assert.equal(decodes, 0, 'ordinary history text should bypass the attachment decoder');
assert.deepEqual(parsed, plain.map(text => ({words: text.trimEnd(), paths: []})));
assert.deepEqual(splitAttachments('正文 \r\n\t@/with spaces\r\n  @~/文件.md \u00a0'), {
  words: '正文', paths: ['/with spaces', '~/文件.md'],
});
assert.deepEqual(splitAttachments('Message\nAttached files on "host":\n  "\\u002ftmp/name" \n\t"~/next"'), {
  words: 'Message', paths: ['/tmp/name', '~/next'],
});
console.log('Attachment prompt encodings and legacy tails pass');

for(const [input,want] of [
 [String.raw`\\?\C:\Users\admin\file.txt`,String.raw`\\?\C:\Users\admin`],
 [String.raw`\\?\C:\file.txt`,'\\\\?\\C:\\'],
 [String.raw`\\server\share\file.txt`,String.raw`\\server\share`],
 ['C:/file.txt','C:/'],['/file.txt','/'],['file.txt','/'],
]) assert.equal(directoryOf(input),want,`parent of ${input} preserves its source root`);

const wordsOutput=await build({stdin:{contents:'export {basename} from "./src/words"',resolveDir:new URL('..',import.meta.url).pathname},bundle:true,platform:'node',format:'esm',write:false});
const {basename}=await import('data:text/javascript;base64,'+Buffer.from(wordsOutput.outputFiles[0].text).toString('base64'));
for(const [input,want] of [[String.raw`\\?\C:\Users\admin\Desktop\khor`,'khor'],['C:\\work\\项目\\','项目'],['/work/project/','project'],['/','/']])assert.equal(basename(input),want,'workspace/file titles use the source path syntax');
