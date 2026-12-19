// Historical, opt-in fixtures for Glisse 1.0.2's WebKit DOM renderer.
// App uses native frosting; install and Vite must not invoke this patcher.
// Keep its scene, texture pool and two blur passes; resolve ordinary blur
// at base texel density; keep the live center on the native compositor.
import {createHash} from 'node:crypto';
import {readFileSync,writeFileSync,renameSync} from 'node:fs';
import {createRequire} from 'node:module';
import path from 'node:path';
import {pathToFileURL} from 'node:url';
import {safariReplacements,wholeFaceReplacements} from "./glisse-safari.mjs";

const original={
 'index.js':'ae5333b33858508fdfd008041da834fe42210357b1fdc79506d59ad574f6bc8f',
 'index.cjs':'245199e47a440849bdc6b27327956df03cf32e2f97c00a790e592bfcbde04359',
};
const legacy={
 'index.js':'3aac8e4027732c96964ce958734bedfb1a6c05294bd87d6fc9c66c266cda629f',
 'index.cjs':'faec4affc2c9a0309182c557ffdadf17ee08011b7e225f1faa398a466b16a731',
};
const resolved={
 'index.js':'85fb9951166d40ca6fd12405857c86d609cfa94dfb97344b742d3de99128649d',
 'index.cjs':'ec4c5a9af24424e2f1bf02028cda9a4dfac3cefe657220f128d6a18ddd4afa75',
};
const wholeFace={
 'index.js':'f78c4757b7fa15085d100832bbac9f119d531c9a3b7be6a9f92e8ac3dc6d5370',
 'index.cjs':'4017c789b59063af0773cd67aced057a95e72ce891ce7678ab5fa1db2d4e98da',
};
const patched={
 'index.js':'78bc39b9a2c339683dcf5687394c3843e2dfa55909f052ea1111e6dcc26d46e3',
 'index.cjs':'132fd5b6201b549abf757696e5e9bae05d56de54fc52130ab1862c966b4c05e2',
};
const hash=source=>createHash('sha256').update(source).digest('hex');
const replacements=[
 ['uniform vec2 stride;','uniform vec2 stride;\nuniform float level;'],
 ['texture(under, st + stride * x)','textureLod(under, st + stride * x, level)'],
 ['step(SOFTEN, "stride")','step(SOFTEN, "stride", "level")'],
 ['const deviation = frost * density;',`const deviation = frost * density;
		// khor: prefilter before sparse high-DPR blur sampling (1.0.2).
		const prefilter = () => {
			gl.bindTexture(gl.TEXTURE_2D, seen);
			gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MIN_FILTER, gl.LINEAR_MIPMAP_LINEAR);
			gl.generateMipmap(gl.TEXTURE_2D);
		};
		const level = Math.max(0, Math.log2(deviation * 0.375));`],
 ['gl.uniform2f(into(on.soften, steps[1]).stride, deviation / width, 0);',`prefilter();
			const horizontal = into(on.soften, steps[1]);
			gl.uniform1f(horizontal.level, level);
			gl.uniform2f(horizontal.stride, deviation / width, 0);`],
 ['gl.uniform2f(into(on.soften, steps[2]).stride, 0, deviation / height);',`prefilter();
			const vertical = into(on.soften, steps[2]);
			gl.uniform1f(vertical.level, level);
			gl.uniform2f(vertical.stride, 0, deviation / height);`],
];

const prologue=[
 '  // Khor paired8 experiment: resolved Gaussian at base LOD for balanced glass.',
 '  // Adjacent texel weights are combined by hardware linear interpolation.',
 '  float sigma = length(stride * vec2(textureSize(under, 0)));',
 '  if (sigma <= 24.0 && sigma >= 0.2) {',
 '    vec2 texel = stride / sigma;',
 '    vec4 paired = textureLod(under, st, 0.0);',
 '    float normalization = 1.0;',
 '    float radius = ceil(sigma * 3.0);',
 '    for (int i = 1; i <= 72; i += 2) {',
 '      float a = float(i);',
 '      if (a > radius) break;',
 '      float w0 = exp(-0.5 * (a / sigma) * (a / sigma));',
 '      float b = a + 1.0;',
 '      float w1 = b <= radius ? exp(-0.5 * (b / sigma) * (b / sigma)) : 0.0;',
 '      float weight = w0 + w1;',
 '      vec2 offset = texel * (a + w1 / weight);',
 '      paired += (textureLod(under, st + offset, 0.0) + textureLod(under, st - offset, 0.0)) * weight;',
 '      normalization += 2.0 * weight;',
 '    }',
 '    colour = paired / normalization;',
 '    return;',
 '  }'
].join('\n');
const beforeShader='uniform float level;\nin vec2 st;\nout vec4 colour;\nvoid main() {';
const beforePrefilter='const prefilter = () => {';
const afterPrefilter=[
 'const prefilter = () => {',
 '\t\t\t// Paired branch reads base texels, so it needs no mip chain.',
 '\t\t\tif (deviation <= 24) {',
 '\t\t\t\tgl.bindTexture(gl.TEXTURE_2D, seen);',
 '\t\t\t\tgl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MIN_FILTER, gl.LINEAR);',
 '\t\t\t\treturn;',
 '\t\t\t}'
].join('\n');
const pairedReplacements=[
 [beforeShader,beforeShader+'\n'+prologue],
 [beforePrefilter,afterPrefilter]
];

const samplingReplacements=[...replacements,...pairedReplacements];
const allReplacements=[...samplingReplacements,...safariReplacements];

export function prefilterSource(source,file){
 if(hash(source)===legacy[file]||hash(source)===resolved[file]||hash(source)===wholeFace[file])source=upstreamSource(source,file);
 if(hash(source)!==original[file])throw Error(`Glisse ${file} differs from pinned 1.0.2; review the upstream fix before updating this patch`);
 for(const [before,after]of allReplacements){
  if(source.split(before).length!==2)throw Error(`Glisse ${file} patch context is not unique: ${before}`);
  source=source.replace(before,after);
 }
 return source;
}

/** Reproduce the pinned upstream entry point for A/B regression fixtures. */
export function upstreamSource(source,file){
 if(hash(source)===original[file])return source;
 const steps=hash(source)===legacy[file]?replacements:hash(source)===resolved[file]?samplingReplacements:hash(source)===wholeFace[file]?[...allReplacements,...wholeFaceReplacements]:hash(source)===patched[file]?allReplacements:null;
 if(!steps)throw Error(`Glisse ${file} is not the verified patched entry point`);
 for(const [before,after]of [...steps].reverse())source=source.replace(after,before);
 if(hash(source)!==original[file])throw Error(`Cannot recover pinned Glisse ${file} for comparison`);
 return source;
}

export function glisseRoot(){
 const require=createRequire(new URL('../package.json',import.meta.url));
 return path.dirname(require.resolve('glisse/package.json'));
}

export function patchGlisse(root=glisseRoot(),checkOnly=false){
 const pkg=JSON.parse(readFileSync(path.join(root,'package.json'),'utf8'));
 if(pkg.version!=='1.0.2')throw Error('Review/remove the WebKit prefilter patch before changing Glisse version');
 // Validate BOTH entry points before writing either one. Repeated installs are safe.
 const changes=Object.keys(original).map(file=>{
  const filename=path.join(root,'dist',file),source=readFileSync(filename,'utf8');
  if(hash(source)===patched[file])return null;
  if(checkOnly)throw Error(`Glisse ${file} lacks the verified WebKit prefilter. Run node scripts/glisse-prefilter.mjs after an install with --ignore-scripts`);
  const result=prefilterSource(source,file);
  if(hash(result)!==patched[file])throw Error(`Unexpected Glisse ${file} patch result`);
  return {filename,result};
 }).filter(Boolean);
 for(const {filename,result}of changes){const temporary=filename+'.khor-patch';writeFileSync(temporary,result);renameSync(temporary,filename);}
 return changes.length;
}

if(process.argv[1]&&pathToFileURL(path.resolve(process.argv[1])).href===import.meta.url){
 const count=patchGlisse(undefined,process.argv.includes('--check'));
 console.log(`Glisse 1.0.2 WebKit prefilter: ${count?'patched both entry points':'verified'}`);
}
