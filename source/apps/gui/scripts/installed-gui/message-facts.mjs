// Fixture-aware assertions. Never dump arbitrary message text or unknown IDs.
import assert from 'node:assert/strict';
export async function installedToolFacts(page,{knownToolIds,knownNames=[]}){
 assert(knownToolIds?.length,'provide the independent synthetic fixture tool IDs');
 const facts=await page.evaluate(({knownNames})=>{
  const visible=node=>node.getClientRects().length&&!node.closest('[aria-hidden=true]');
  const groups=[...document.querySelectorAll('[data-chat-activity-kind=tools]')].filter(visible).map(group=>{
   const count=[...group.querySelectorAll('[data-chat-activity-count]')].find(visible),latest=group.querySelector('[data-chat-activity-preview]'),trigger=group.querySelector('[data-chat-older-tools]');
   return{count:count?Number(count.textContent.trim()):null,partial:group.dataset.chatActivityPartial==='true',expanded:trigger?.getAttribute('aria-expanded')==='true',latestId:latest?.dataset.chatActivityPreview??null,latestStatus:latest?.dataset.toolStatus??null,matchedNames:knownNames.filter(name=>latest?.textContent.includes(name))};
  });
  const tools=[...document.querySelectorAll('[data-chat-tool][data-tool-id]')].filter(visible).map(tool=>({id:tool.dataset.toolId,status:tool.dataset.toolStatus,kind:tool.dataset.toolKind}));
  return{groups,tools};
 },{knownNames});
 for(const group of facts.groups){if(group.latestId)assert(knownToolIds.includes(group.latestId),'unexpected non-fixture tool ID');if(group.count!==null)assert(Number.isInteger(group.count)&&group.count>=0);}
 for(const tool of facts.tools)assert(knownToolIds.includes(tool.id),'unexpected non-fixture expanded tool ID');
 return facts;
}
export function compareToolSurfaces(surfaces){
 assert(surfaces.length>=2,'compare the same synthetic scope on at least two actual surfaces');
 const first=surfaces[0];assert(first.fixtureDigest&&first.range,'record synthetic fixture digest and loaded scope');
 for(const surface of surfaces.slice(1)){assert.equal(surface.fixtureDigest,first.fixtureDigest);assert.equal(surface.range,first.range);assert.deepEqual(surface.facts,first.facts,'tool count/latest/order/state differs across surfaces');}
 return{matched:true,surfaces:surfaces.map(surface=>({name:surface.name,build:surface.build,transport:surface.transport})),range:first.range};
}
export async function verifyInstalledMessageSemantics(page,{answers=[],publicSummaries=[],quotedUser=[],forbiddenOutsideUser=[],genericActivitiesAtLeast=0}){
 assert(answers.length+publicSummaries.length+quotedUser.length>0,'supply known synthetic semantic markers');
 for(const marker of answers){const item=page.locator('[data-chat-message]').getByText(marker,{exact:false}).first();await item.waitFor();assert(await item.isVisible(),'partial/final answer was folded into activity');}
 for(const marker of publicSummaries){
  const summaries=page.locator('[data-chat-reasoning][data-reasoning-kind=summary]');let found=false;
  for(let index=0;index<await summaries.count();index++){
   const summary=summaries.nth(index),toggle=summary.locator('[data-reasoning-toggle]');
   if(await toggle.getAttribute('aria-expanded')!=='true')await toggle.click();
   if(await summary.getByText(marker,{exact:false}).count()){assert(await summary.getByText(marker,{exact:false}).first().isVisible());found=true;break;}
  }
  assert(found,'public reasoning summary is missing or misclassified');
 }
 for(const marker of quotedUser)assert(await page.locator('[data-chat-user-message]').getByText(marker,{exact:false}).count()>0,'user quotation was removed');
 const forbidden=await page.evaluate(markers=>{const roots=[...document.querySelectorAll('[data-chat-column]')].filter(node=>node.getClientRects().length);let count=0;for(const root of roots){const walker=document.createTreeWalker(root,NodeFilter.SHOW_TEXT);let node;while(node=walker.nextNode())if(!node.parentElement?.closest('[data-chat-user-message]')&&markers.some(marker=>node.textContent.includes(marker)))count++;}return count;},forbiddenOutsideUser);
 assert.equal(forbidden,0,'raw reasoning/internal fixture marker appeared outside a user quote');
 assert(await page.locator('[data-chat-reasoning][data-reasoning-kind=activity]').count()>=genericActivitiesAtLeast);
 const emptyTitles=await page.locator('[data-chat-reasoning] [data-reasoning-toggle]').evaluateAll(nodes=>nodes.filter(node=>!node.textContent.trim()).length);assert.equal(emptyTitles,0);
 return{visibleAnswers:answers.length,publicSummaries:publicSummaries.length,retainedUserQuotations:quotedUser.length,forbiddenOutsideUser:0,emptyReasoningTitles:0};
}
