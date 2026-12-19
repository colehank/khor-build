import {isLocalRead} from './local-read-policy.mjs';

/** A server-side allowlist in front of the already running desktop service.
 * Its credential never enters runtime metadata, browser JavaScript or replies. */
export function localReadSource({origin,token,request=fetch}){
 const address=new URL(origin);
 if(address.protocol!=='http:'||!['127.0.0.1','[::1]','localhost'].includes(address.hostname))throw new Error('Local Lab reads require a loopback service');
 const cache=new Map(),pending=new Map();
 const ttl=command=>command==='usage'?30000:command==='load'||command==='devices'?2000:5000;
 return {name:'local-read-source',configureServer(server){
  server.middlewares.use('/__real_data',async(req,res)=>{
   const reply=(status,value)=>{res.writeHead(status,{'Content-Type':'application/json','Cache-Control':'no-store','X-Khor-Lab-Source':'local-read'});res.end(JSON.stringify(value));};
   try{
    if(req.method!=='POST'){reply(405,'本机数据只接受只读查询');return;}
    const path=new URL(req.url,'http://localhost'),command=path.pathname.slice(1);
    const chunks=[];let bytes=0;for await(const chunk of req){bytes+=chunk.length;if(bytes>8192){reply(413,'查询内容过大');return;}chunks.push(Buffer.from(chunk));}
    let body;try{body=JSON.parse(Buffer.concat(chunks).toString('utf8')||'{}');}catch{reply(400,'查询格式错误');return;}
    if(!body||typeof body!=='object'||Array.isArray(body)||path.search||!isLocalRead(command,body)){reply(403,'此入口只提供机器和额度的读取');return;}
    const args=command==='preview_account'?{machine:body.machine,provider:body.provider,name:body.name,kind:body.kind,base_url:body.base_url??null,key:body.key??null}:command==='subscription_candidates'?{machine:body.machine}:command==='load'?{machine:body.machine,top:body.top,by:body.by,desc:body.desc}:command==='khor_agent'?{action:'read'}:{};
    if(command==='load'&&(typeof args.machine!=='string'||!Number.isInteger(args.top)||args.top<1||args.top>1000)){reply(400,'机器指标查询格式错误');return;}
    if(['subscription_candidates','preview_account'].includes(command)){
     if(typeof args.machine!=='string'||!args.machine.trim()){reply(400,'请选择机器');return;}
     if(command==='preview_account'&&(!['sub','bill'].includes(args.kind)||typeof args.provider!=='string'||typeof args.name!=='string'||[args.base_url,args.key].some(value=>value!==null&&typeof value!=='string'))){reply(400,'查询内容格式错误');return;}
     // Never put a temporary query key in a cache key or stored reading.
     const response=await request(new URL('/api/'+command,address),{method:'POST',headers:{'Content-Type':'application/json',Authorization:'Bearer '+token},body:JSON.stringify(args),signal:AbortSignal.timeout(20000)});
     if(!response.ok)throw new Error('local-read-refused');reply(200,await response.json());return;
    }
    const key=command+JSON.stringify(args),held=cache.get(key);
    if(held&&Date.now()-held.at<ttl(command)){reply(200,held.value);return;}
    if(!pending.has(key)){
     const read=(async()=>{
      const response=await request(new URL('/api/'+command,address),{method:'POST',headers:{'Content-Type':'application/json',Authorization:'Bearer '+token},body:JSON.stringify(args),signal:AbortSignal.timeout(command==='usage'?60000:20000)});
      if(!response.ok)throw new Error('local-read-refused');
      const value=await response.json();cache.delete(key);cache.set(key,{at:Date.now(),value});
      while(cache.size>64)cache.delete(cache.keys().next().value);
      return value;
     })();
     pending.set(key,read);void read.finally(()=>pending.delete(key)).catch(()=>{});
    }
    reply(200,await pending.get(key));
   }catch{if(!res.headersSent)reply(503,'暂时无法读取本机数据，请确认正式 Khor 正在运行');}
  });
 }};
}
