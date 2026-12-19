import assert from 'node:assert/strict';

/** Compare painted writing edges, not just two containers' max-width rules. */
export async function assertComposerAlignment(page){
 const input=page.locator('[data-chat-input]:visible,[data-chat-composer]:visible').first();
 await input.evaluate(async node=>{await document.fonts.ready;await Promise.all(node.closest('[data-session-screen],[data-chat-surface]').getAnimations({subtree:true}).filter(a=>a.effect?.getComputedTiming().iterations!==Infinity).map(a=>a.finished.catch(()=>{})));});
 const {reading,writing}=await input.evaluate(node=>{
  const column=node.closest('[data-session-screen],[data-chat-surface]').querySelector('[data-chat-column]'),r=column.getBoundingClientRect();
  const box=node.getBoundingClientRect(),style=getComputedStyle(node),shell=node.closest('[data-chat-box]').getBoundingClientRect();
  return {reading:{x:r.x,width:r.width},writing:{left:box.left+parseFloat(style.borderLeftWidth)+parseFloat(style.paddingLeft),right:box.right-parseFloat(style.borderRightWidth)-parseFloat(style.paddingRight),shell:{left:shell.left,right:shell.right}}};
 });
 assert(Math.abs(reading.x-writing.left)<=1,'Input text starts at the transcript edge: '+JSON.stringify({reading,writing}));
 assert(Math.abs(reading.x+reading.width-writing.right)<=1,'Input text ends at the transcript edge: '+JSON.stringify({reading,writing}));
 assert(writing.shell.left<reading.x&&writing.shell.right>reading.x+reading.width,'The glass extends beyond both text edges');
 return{reading,writing};
}
