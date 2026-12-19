import {memo,type CSSProperties} from 'react';
import {Glass} from 'glisse';

/** A childless material backing has no reading state. Keep unrelated content
 * renders out of the SDK's per-render rim refit; its own resize/theme/press
 * lifecycle and actual variant/tint/style changes still run normally. */
export const GlassMaterial=memo(Glass);
export const GLASS_DECORATION_STYLE:CSSProperties={position:'absolute',inset:0,borderRadius:'inherit',zIndex:-1,pointerEvents:'none'};
