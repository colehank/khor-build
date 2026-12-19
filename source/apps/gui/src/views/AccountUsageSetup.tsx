import {useEffect,useState} from 'react';
import {fetchQuotaBoard,said,type AccountRing} from '@/api';
import type {KhorAgentAccount} from '@/gen/bindings/KhorAgentAccount';
import {gui} from '@/gen/catalog';
import {Button} from '@/components/ui/button';
import {Input} from '@/components/ui/input';
import {managePi} from '@/lib/pi-accounts';
import {canReuseModelKey,queryKeySupported,queryNeedsAdmin,usageProvider} from '@/lib/account-capabilities';
import {until,money,markOfCode} from '@/words';

/** One account ID, two optional capabilities. Query credentials stay on its home. */
export function AccountUsageSetup({account,onAccount,onBusy}:{account:KhorAgentAccount;onAccount:(account:KhorAgentAccount)=>void;onBusy:(busy:boolean)=>void}){
 const [row,setRow]=useState<AccountRing>(),[key,setKey]=useState(''),[editing,setEditing]=useState(false);
 const [base,setBase]=useState(account.base_url??''),[budget,setBudget]=useState(''),[unit,setUnit]=useState('');
 const [error,setError]=useState<string|null>(null),[busy,setBusy]=useState(false),[loading,setLoading]=useState(true);
 const read=async()=>{const rows=await fetchQuotaBoard(),found=rows.find(row=>row.reading.account===account.id);setRow(found);return found;};
 useEffect(()=>{let live=true;setLoading(true);void fetchQuotaBoard().then(rows=>{
   if(!live)return;const found=rows.find(row=>row.reading.account===account.id);setRow(found);setBase(found?.base_url??account.base_url??'');setBudget(found?.budget==null?'':String(found.budget));setUnit(found?.unit??'');
  },reason=>{if(live)setError(said(reason));}).finally(()=>{if(live)setLoading(false);});return()=>{live=false;};},[account.id]);
 const sub=row?.kind==='sub',provider=usageProvider(account.provider),supports=queryKeySupported(provider),currencyMark=row?.unit??markOfCode(row?.reading.currency??null);
 const missingQuery=!row||['usage-not-configured','no-key'].includes(row.reading.trouble??'');
 const save=async(reuse=false)=>{
  if(busy||loading)return;
  if(!reuse&&!key.trim()&&!row)return;
  if(budget.trim()&&(!Number.isFinite(Number(budget))||Number(budget)<=0)){setError(gui.accounts_budget_hint);return;}
  setBusy(true);onBusy(true);setError(null);
  try{const result=await managePi(account.home,{operation:'usage_configure',account:account.id,...(reuse?{reuse:true}:key.trim()?{key:key.trim()}:{}),
    ...(row?{base_url:base.trim()||null,budget:budget.trim()?Number(budget):null,unit:unit.trim()||null}:{})});
   if(result.accountInfo)onAccount(result.accountInfo);setKey('');setEditing(false);await read();
  }catch(reason){setError(said(reason));}finally{setBusy(false);onBusy(false);}
 };
 return <section data-account-usage className="space-y-row">
    <h3 className="text-callout font-label">{gui.account_usage}</h3>
  <div className="space-y-in text-callout text-secondary-foreground" aria-busy={loading||undefined}>
   <p>{loading?gui.agent_model_loading:sub?gui.account_subscription_source:gui.account_api_source}{row?.reading.plan?` · ${row.reading.plan}`:''}</p>
   {loading?null:row?.reading.trouble?<p>{row.reading.trouble==='usage-not-configured'?gui.account_query_connect:gui.account_usage_unavailable}</p>:<>
    {row?.reading.remaining!=null&&<p>{gui.accounts_remaining} · {money(row.reading.remaining,currencyMark)}</p>}
    {row?.reading.windows.map((window,index)=><p key={index} data-account-window>{window.span==='five_hour'?gui.quota_five_hour:window.span==='seven_day'?gui.quota_seven_day:typeof window.span==='string'?window.span:window.span.other} · {Math.round(window.used_pct??0)}%{window.resets_at?` · ${gui.accounts_resets} ${until(window.resets_at*1000)}`:''}</p>)}
    {row?.reading.spent!=null&&<p>{gui.accounts_spent} · {money(row.reading.spent,currencyMark)}</p>}
   </>}
  </div>
  {!sub&&supports&&<>
   {!editing?<div className="flex flex-wrap gap-in"><Button size="sm" variant="secondary" data-account-usage-edit disabled={loading||busy} onClick={()=>setEditing(true)}>{missingQuery?gui.account_query_connect:gui.accounts_edit}</Button>
    {account.configured&&missingQuery&&canReuseModelKey(provider)&&account.auth_type==='api_key'&&<Button size="sm" variant="ghost" disabled={busy||loading} data-account-reuse onClick={()=>void save(true)}>{gui.account_reuse_key}</Button>}</div>:<div className="space-y-row" data-account-query-form>
    {provider==='newapi'&&<label className="flex flex-col gap-in text-callout text-muted-foreground">{gui.accounts_address}<Input value={base} onChange={e=>setBase(e.target.value)} placeholder="https://"/></label>}
    <label className="flex flex-col gap-in text-callout text-muted-foreground">{gui.account_api_key}<Input type="password" autoComplete="off" value={key} data-account-query-key onChange={e=>setKey(e.target.value)} placeholder={gui.accounts_key_keep}/></label>
    {queryNeedsAdmin(provider)&&<p className="text-caption text-secondary-foreground">{gui.accounts_needs_admin}</p>}
    <details className="space-y-row"><summary className="text-callout text-secondary-foreground">{gui.advanced}</summary>
     {['claude','openai','openrouter'].includes(provider)&&<label className="flex flex-col gap-in text-callout text-muted-foreground">{gui.accounts_budget}<Input inputMode="decimal" value={budget} onChange={e=>setBudget(e.target.value)} placeholder={gui.accounts_budget_hint}/></label>}
     <label className="flex flex-col gap-in text-callout text-muted-foreground">{gui.accounts_unit}<Input value={unit} onChange={e=>setUnit(e.target.value)}/></label>
    </details>
    <div className="flex justify-end gap-in"><Button size="sm" variant="ghost" disabled={busy} onClick={()=>{setEditing(false);setKey('');}}>{gui.delete_keep}</Button><Button size="sm" disabled={busy} data-account-query-save onClick={()=>void save()}>{gui.watch_save}</Button></div>
   </div>}
  </>}
  {!sub&&!supports&&<p className="text-callout text-secondary-foreground">{gui.account_usage_unsupported}</p>}
  {error&&<p role="alert" className="text-callout text-state-failed">{error}</p>}
 </section>;
}
