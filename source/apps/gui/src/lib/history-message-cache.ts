// Fully hydrated long messages have a small shared revisit budget, independent
// of the visible-record admission budget. Nothing is persisted to disk.
const bodies=new Map<string,string>();
const LIMIT=4*1024*1024;
let bytes=0;
export const historyMessageCache={
  get(key:string){const body=bodies.get(key);if(body!==undefined){bodies.delete(key);bodies.set(key,body);}return body;},
  set(key:string,body:string){
    const size=body.length*2+key.length*2;
    if(size>LIMIT||body.length<16*1024)return;
    const old=bodies.get(key);if(old!==undefined){bytes-=old.length*2+key.length*2;bodies.delete(key);}
    bodies.set(key,body);bytes+=size;
    while(bytes>LIMIT||bodies.size>32){const first=bodies.keys().next().value!;bytes-=bodies.get(first)!.length*2+first.length*2;bodies.delete(first);}
  },
};
