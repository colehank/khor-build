import type {AccountRing} from '../../src/gen/bindings/AccountRing';
import type {DeviceRow} from '../../src/gen/bindings/DeviceRow';
import type {KhorAgentAccount} from '../../src/gen/bindings/KhorAgentAccount';
import {usageProvider} from '../../src/lib/account-capabilities';
import {FixtureRefusal} from './navigation';
import {msg} from '../../src/gen/catalog';

const modelProvider=(provider:string)=>({claude:'anthropic',codex:'openai-codex',moonshot:'moonshotai','moonshot-cn':'moonshotai-cn'} as Record<string,string>)[provider]??provider;

/** Synthetic accounts share the native ID across login, model access and readings.
 * Secret values are discarded; only the successful configuration is simulated. */
export function accountFixture(devices:DeviceRow[],quota:AccountRing[]){
 let counter=0;
 const template=quota[0]?structuredClone(quota[0]):null;
 const models:KhorAgentAccount[]=quota.map(row=>({id:row.reading.account,name:row.reading.name,home:row.reading.home,home_name:row.home_name,
  provider:modelProvider(row.reading.provider),base_url:row.base_url,auth_type:row.kind==='sub'?'oauth':'api_key',
  configured:row.reading.account==='fixture'||['deepseek','openrouter'].includes(row.reading.provider),
  default_model:row.reading.account==='fixture'?'claude-sonnet-4-6':row.reading.provider==='deepseek'?'deepseek-chat':row.reading.provider==='openrouter'?'openai/gpt-5.4':'',
 }));
 const home=(id:string)=>{const device=devices.find(device=>device.id===id&&device.hosts&&!device.sponsor);if(!device||device.paused)throw new FixtureRefusal('Lab: credential home is unavailable');return device;};
 const ring=(id:string,device:DeviceRow,provider:string,name:string,sub=false):AccountRing=>{
  if(!template)throw new FixtureRefusal('Lab: no credential home');
  const result=structuredClone(template),seconds=Math.floor(Date.now()/1000);
  Object.assign(result,{home_name:device.name,mine:device.me,age_ms:0,strain:null,base_url:null,budget:null,unit:null,pinned:false,kind:sub?'sub':'bill'});
  Object.assign(result.reading,{account:id,home:device.id,name,provider,fill:sub?.27:null,spent:null,limit:null,remaining:sub?null:84.5,currency:'USD',trouble:null,at_ms:Date.now(),
   windows:sub?[{span:'five_hour',scope:null,used_pct:27,resets_at:seconds+5400,active:true,severity:null},{span:'seven_day',scope:null,used_pct:54,resets_at:seconds+4*86400,active:true,severity:null}]:[],
   resets_at:sub?seconds+5400:null,plan:sub?(provider==='claude'?'Max 20x':'Plus'):null,models:[],days:[],model_days:[],model_tokens:[],spent_this_month:null,spent_all_time:null,credits:null});
  return result;
 };
 const local=devices.find(device=>device.me)??devices[0];
 if(local){const row=ring('lab-model-only',local,'claude','Claude API · 尚未配置额度');row.reading.trouble='usage-not-configured';row.reading.remaining=null;quota.push(row);
  models.push({id:row.reading.account,name:row.reading.name,home:local.id,home_name:local.name,provider:'anthropic',base_url:null,auth_type:'api_key',configured:true,default_model:'claude-sonnet-4-6'});}
 const initialRows=structuredClone(quota),initialModels=structuredClone(models);
 const find=(id:string)=>{const account=models.find(account=>account.id===id);if(!account)throw new FixtureRefusal('Lab: account does not exist');return account;};
 function configure(machine:string,p:Record<string,any>){
  const device=home(machine),old=p.account?find(p.account):null;
  if(old&&old.home!==machine)throw new FixtureRefusal('Lab: account belongs to another credential home');
  const provider=usageProvider(old?.provider??String(p.provider));
  if(p.reuse&&!['newapi','openrouter'].includes(provider))throw new FixtureRefusal('Lab: this provider needs separate usage credentials');
  if(p.reuse&&(!old?.configured||old.auth_type!=='api_key'))throw new FixtureRefusal('Lab: reuse requires a model API key on this account');
  const id=old?.id??`lab-api-${++counter}`,name=String(p.name||old?.name||provider);
  if(!old&&!String(p.key??'').trim())throw new FixtureRefusal('Lab: usage query key is missing');
  let row=quota.find(row=>row.reading.account===id);
  if(!row){row=ring(id,device,provider,name);quota.push(row);}
  if(row.kind==='sub'&&['key','reuse','budget','unit','base_url'].some(key=>p[key]!=null))throw new FixtureRefusal('Lab: subscription keeps its native sign-in');
  if(provider==='newapi'&&!(p.base_url||row.base_url||old?.base_url))throw new FixtureRefusal('Lab: gateway address is missing');
  row.reading.name=name;
  if(p.base_url!==undefined)row.base_url=p.base_url||null;
  if(p.budget!==undefined)row.budget=p.budget;
  if(p.unit!==undefined)row.unit=p.unit;
  if(p.key||p.reuse){row.reading.trouble=null;row.reading.remaining=provider==='claude'||provider==='openai'?null:84.5;row.reading.spent=['claude','openai','openrouter'].includes(provider)?15.5:null;row.reading.limit=row.budget;row.reading.fill=row.budget?15.5/row.budget:null;}
  const account=old??{id,name,home:machine,home_name:device.name,provider:modelProvider(provider),base_url:row.base_url,auth_type:null,configured:['newapi','deepseek','moonshot','moonshot-cn','openrouter'].includes(provider),default_model:''};
  account.name=name;if(!old)models.push(account);return {status:'done',account:id,accountInfo:account};
 }
 function login(machine:string,setup:Record<string,any>){
  const device=home(machine),old=setup.account?find(setup.account):null;
  if(old&&old.home!==machine)throw new FixtureRefusal('Lab: account belongs to another credential home');
  const id=old?.id??`lab-model-${++counter}`,provider=String(setup.provider),name=String(setup.name||old?.name||provider);
  const account:KhorAgentAccount={id,name,home:machine,home_name:device.name,provider,base_url:setup.baseUrl||null,auth_type:setup.authType,configured:true,default_model:old?.default_model??''};
  const index=models.findIndex(a=>a.id===id);if(index<0)models.push(account);else models[index]=account;
  let row=quota.find(row=>row.reading.account===id);
  if(!row){row=ring(id,device,usageProvider(provider),name);row.base_url=account.base_url;
   if(!['deepseek','moonshotai','moonshotai-cn'].includes(provider)){row.reading.trouble='usage-not-configured';row.reading.remaining=null;}quota.push(row);}
  row.reading.name=name;return account;
 }
 function route(path:string,p:Record<string,any>):{answer:unknown}|undefined{
  if(path==='subscription_candidates'){
   home(p.machine);return {answer:['claude','codex'].map(provider=>({provider,vendor:provider==='claude'?'Claude Code':'Codex',account:quota.find(row=>row.kind==='sub'&&row.reading.home===p.machine&&row.reading.provider===provider)?.reading.account??null}))};
  }
  if(path==='preview_account'){
   const device=home(p.machine),provider=String(p.provider),row=ring('account-preview',device,provider,String(p.name),p.kind==='sub');
   if(p.kind!=='sub'&&!p.key){row.reading.trouble='usage-not-configured';row.reading.remaining=null;}
   return {answer:row};
  }
  if(path==='import_subscription'){
   const device=home(p.machine),provider=String(p.provider);if(!['claude','codex'].includes(provider))throw new FixtureRefusal('Lab: unsupported subscription');
   const existing=quota.find(row=>row.kind==='sub'&&row.reading.home===device.id&&row.reading.provider===provider);if(existing)return {answer:existing.reading.account};
   const id=`lab-sub-${++counter}`,row=ring(id,device,provider,msg.sub_auto_name(provider==='claude'?'Claude Code':'Codex'),true);quota.push(row);
   models.push({id,name:row.reading.name,home:device.id,home_name:device.name,provider:modelProvider(provider),base_url:null,auth_type:null,configured:false,default_model:''});return {answer:id};
  }
  if(path==='register_account')return {answer:configure(local.id,p).account};
  if(path==='update_account'){configure(find(p.id).home,{...p,account:p.id});return {answer:null};}
  if(path==='rename_account'){const account=find(p.id);account.name=String(p.name);const row=quota.find(row=>row.reading.account===p.id);if(row)row.reading.name=account.name;return {answer:null};}
  if(path==='pin_account'){const row=quota.find(row=>row.reading.account===p.id);if(row)row.pinned=!!p.on;return {answer:null};}
  if(path==='remove_account'){const row=quota.findIndex(row=>row.reading.account===p.id),model=models.findIndex(model=>model.id===p.id);if(row>=0)quota.splice(row,1);if(model>=0)models.splice(model,1);return {answer:null};}
 }
 return {models,configure,login,route,reset(){counter=0;quota.splice(0,quota.length,...structuredClone(initialRows));models.splice(0,models.length,...structuredClone(initialModels));}};
}
