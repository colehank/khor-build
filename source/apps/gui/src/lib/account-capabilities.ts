/** The account keeps its identity; provider words describe how each capability is read. */
const usageAliases:Record<string,string>={anthropic:'claude','moonshotai':'moonshot','moonshotai-cn':'moonshot-cn','openai-codex':'codex'};
export const usageProvider=(provider:string)=>usageAliases[provider]??provider;
export const queryKeySupported=(provider:string)=>['newapi','claude','openai','deepseek','moonshot','moonshot-cn','openrouter'].includes(usageProvider(provider));
export const queryNeedsAdmin=(provider:string)=>['claude','openai'].includes(usageProvider(provider));
export const canReuseModelKey=(provider:string)=>['newapi','openrouter'].includes(usageProvider(provider));
export const subscriptionProvider=(provider:string)=>provider==='anthropic'?'claude':provider==='openai-codex'?'codex':null;
