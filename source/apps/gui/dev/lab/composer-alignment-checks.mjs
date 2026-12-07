import assert from 'node:assert/strict';

/** Compare painted writing edges, not just two containers' max-width rules. */
export async function assertComposerAlignment(page){
 const column=page.locator('[data-chat-column]:visible').first(),input=page.locator('[data-chat-input]:visible,[data-chat-composer]:visible').first();
 const reading=await column.boundingBox(),writing=await input.evaluate(node=>{
  const box=node.getBoundingClientRect(),style=getComputedStyle(node),shell=node.closest('[data-chat-box]').getBoundingClientRect();
  return {left:box.left+parseFloat(style.borderLeftWidth)+parseFloat(style.paddingLeft),right:box.right-parseFloat(style.borderRightWidth)-parseFloat(style.paddingRight),shell:{left:shell.left,right:shell.right}};
 });
 assert(Math.abs(reading.x-writing.left)<=1,'Input text starts at the transcript edge: '+JSON.stringify({reading,writing}));
 assert(Math.abs(reading.x+reading.width-writing.right)<=1,'Input text ends at the transcript edge: '+JSON.stringify({reading,writing}));
 assert(writing.shell.left<reading.x&&writing.shell.right>reading.x+reading.width,'The glass extends beyond both text edges');
 return{reading,writing};
}
