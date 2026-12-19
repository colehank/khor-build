// The long-history Lab reveals its first wire page before its initial readable
// room has finished filling. Fixture gestures start from the actual ready tail.
export const waitForPreparedHistoryTail=page=>page.waitForFunction(()=>{
 const view=document.querySelector('[data-chat-scroll]'),column=document.querySelector('[data-chat-column]');
 return view&&column?.getAttribute('aria-busy')!=='true'
  &&view.scrollTop>view.clientHeight*2+1
  &&Math.abs(view.scrollHeight-view.clientHeight-view.scrollTop)<2;
},null,{timeout:30000});
