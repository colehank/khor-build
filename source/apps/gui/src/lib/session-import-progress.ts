// UI-only coordination. The execution home's admission remains authoritative.
const active=new Set<string>();
const key=(home:string,agent:string,native:string)=>JSON.stringify([home,agent,native]);
export function markImportApplying(home:string,agent:string,native:string,on:boolean){const value=key(home,agent,native);if(on)active.add(value);else active.delete(value);}
export const isImportApplying=(home:string,agent:string,native:string)=>active.has(key(home,agent,native));
