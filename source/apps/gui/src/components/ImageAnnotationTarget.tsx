import {createContext,useContext} from 'react';
import type {SessionRow} from '@/api';
export type AnnotationTarget={id:string;kind:'gui'|'khor';title:string};
const Target=createContext<AnnotationTarget|null>(null);
export const ImageAnnotationTarget=Target.Provider;
export const useImageAnnotationTarget=()=>useContext(Target);
// A draft preview retains its editable original even though the attached file is a rendered PNG.
export const ImageAnnotationSource=createContext<{annotation?:string;pendingKey:string}|null>(null);
export function annotationTarget(row:SessionRow):AnnotationTarget{
 return {id:row.id,kind:row.kind==='broadcast'?'khor':'gui',title:row.title};
}
