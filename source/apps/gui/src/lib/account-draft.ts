import type {AccountPreviewRequest} from '@/api';
import type {KhorAgentAccount} from '@/gen/bindings/KhorAgentAccount';
import type {DiscoveredSubscription} from '@/hooks/use-subscription-discovery';
import {usageProvider} from './account-capabilities';

/** Page-owned only: never put a registration draft into persisted settings. */
export type AccountDraft={
 id:string;home:string;provider:string;providerName:string;name:string;baseUrl:string;authType:string;
 wantModel:boolean;wantUsage:boolean;reuseKey:boolean;usageSource:'key'|'existing';queryKey:string;
 subscription:DiscoveredSubscription|null;
};
export type StagedAccount={draft:AccountDraft;receipt?:KhorAgentAccount;imported?:string};
export type AccountPreview={key:string;name:string;home:string;provider:string;status:'loading'|'ready'|'error';ring:import('@/api').AccountRing|null;error?:string};
export const draftPreviewRequest=(draft:AccountDraft):AccountPreviewRequest=>({
 provider:usageProvider(draft.provider),name:draft.name,
 kind:draft.wantUsage&&draft.usageSource==='existing'?'sub':'bill',
 base_url:draft.baseUrl||null,key:draft.wantUsage&&draft.usageSource==='key'&&!draft.reuseKey?draft.queryKey||null:null,
});
