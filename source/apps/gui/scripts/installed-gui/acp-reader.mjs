// Launched only with the disposable vendor index created by reading-matrix.
import fs from 'node:fs';
import readline from 'node:readline';
const index=process.argv[2],send=value=>console.log(JSON.stringify({jsonrpc:'2.0',...value}));
readline.createInterface({input:process.stdin}).on('line',line=>{
 const {id,method,params={}}=JSON.parse(line);if(id===undefined)return;
 const rows=JSON.parse(fs.readFileSync(index,'utf8')),source=rows.find(row=>row.id===params.sessionId);
 if(method==='initialize')send({id,result:{protocolVersion:1,agentCapabilities:{sessionCapabilities:{list:{}}},agentInfo:{name:'rc44-independent-reader',version:'1.0'},_meta:{sessionRead:{supported:true}}}});
 else if(method==='session/list')send({id,result:{sessions:rows.map(row=>({sessionId:row.id,title:row.title,cwd:row.cwd,updatedAt:fs.statSync(row.file).mtime.toISOString()}))}});
 else if(method==='_session/read'&&source){
  const records=fs.readFileSync(source.file,'utf8').trim().split('\n').filter(Boolean).map(value=>JSON.parse(value));
  const cursor=params.replayFrom?.type==='cursor'?String(params.replayFrom.cursorId).split(':'):null;
  if(cursor&&(Number(cursor[0])!==source.generation||Number(cursor[1])>records.length)){send({id,error:{code:-32602,message:'isolated cursor replaced',data:{reason:'invalid_cursor'}}});return;}
  for(const update of records.slice(cursor?Number(cursor[1]):0))send({method:'session/update',params:{sessionId:source.id,update}});
  send({id,result:{cursorId:source.generation+':'+records.length}});
 }else send({id,error:{code:-32601,message:'isolated read-only provider rejects execution'}});
});
