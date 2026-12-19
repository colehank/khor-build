import {StateEffect, StateField, type ChangeDesc} from '@codemirror/state';
import type {PendingFile} from '@/lib/composer-files';

/** The visible document stays plain text. Ranges retain source identity, so
 * equal filenames on different machines/directories never alias. */
export type ComposerReference = {from:number;to:number;file:PendingFile};
export type MentionRange = {from:number;to:number};
export const referenceLabel = (source:Pick<PendingFile,'name'>) => `[${source.name}]`;
export const setReferenceFiles=StateEffect.define<readonly PendingFile[]>();

function mapReferences(references:readonly ComposerReference[],changes:ChangeDesc) {
 return references.flatMap(reference=>{
  let touched=false;
  changes.iterChangedRanges((from,to)=>{
   if(from<reference.to&&to>reference.from||from===to&&from>reference.from&&from<reference.to)touched=true;
  });
  return touched?[]:[{...reference,from:changes.mapPos(reference.from,1),to:changes.mapPos(reference.to,-1)}];
 });
}
export const setComposerReferences=StateEffect.define<readonly ComposerReference[]>({map:mapReferences});
export const composerReferences=StateField.define<readonly ComposerReference[]>({
 create:()=>[],
 update(references,tr){
  if(!tr.docChanged&&!tr.effects.some(effect=>effect.is(setComposerReferences)||effect.is(setReferenceFiles)))return references;
  let next=tr.docChanged?mapReferences(references,tr.changes):references;
  for(const effect of tr.effects)if(effect.is(setComposerReferences))next=effect.value;
  for(const effect of tr.effects)if(effect.is(setReferenceFiles))next=next.map(reference=>({...reference,file:effect.value.find(file=>file.key===reference.file.key)??reference.file}));
  return next.filter(reference=>reference.from>=0&&reference.to<=tr.newDoc.length&&tr.newDoc.sliceString(reference.from,reference.to)===referenceLabel(reference.file));
 },
});
