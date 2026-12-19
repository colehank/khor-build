export function glisseRoot(): string;
export function patchGlisse(root?: string, checkOnly?: boolean): number;
export function prefilterSource(source: string, file: 'index.js'|'index.cjs'): string;
export function upstreamSource(source: string, file: 'index.js'|'index.cjs'): string;
