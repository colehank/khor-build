import {readPerformance} from '@/lib/read-performance';
import {forwardRef,memo,useLayoutEffect,useSyncExternalStore,type ComponentProps} from 'react';
import {Glass,TabBar,type TabBarProps} from 'glisse';
import {GlassMaterial,GLASS_DECORATION_STYLE} from '@/components/GlassMaterial';
import {useNativeNavigationChrome} from '@/hooks/use-native-navigation-chrome';
export {useNativeNavigationChrome} from '@/hooks/use-native-navigation-chrome';
import {navigationSelection,type NavigationFeedback} from '@/lib/navigation-feedback';
import {cn} from '@/lib/utils';

const emptySubscribe=()=>()=>{};
const emptySnapshot=()=>null;
// Confirming and retiring a pending route can publish distinct snapshots with
// the same effective SDK props. Keep that bookkeeping out of its rim refit;
// changed items/value/events and the SDK's own motion still update normally.
const StableNavigationTabs=memo(TabBar);

/** SDK selection and spring motion own ordinary navigation. Native transparent
 * windows keep their platform material instead of painting a second backdrop. */
export const NavigationTabs=forwardRef<HTMLDivElement,TabBarProps&{feedback?:NavigationFeedback}>(function NavigationTabs({items,value:actual,defaultValue,link,onValueChange,className,feedback,...props},ref){
  const native=useNativeNavigationChrome();
  const pending=useSyncExternalStore(feedback?.subscribe??emptySubscribe,feedback?.snapshot??emptySnapshot,emptySnapshot);
  const value=navigationSelection(actual,pending);
  useLayoutEffect(()=>{feedback?.settle(actual??null)},[feedback,actual]);
  useLayoutEffect(()=>{readPerformance('selection.commit')},[value]);
  if(!native)return <StableNavigationTabs {...props} ref={ref} data-khor-glisse="tab-bar" items={items} value={value} defaultValue={defaultValue} link={link} onValueChange={onValueChange} className={className}/>;
  return <div {...props} ref={ref} role="tablist" data-navigation-glass-native className={cn('glass flex items-center rounded-full p-glass-pad',className)}>
    {items.map(item=><button key={item.value} type="button" role="tab" aria-selected={value===item.value} onClick={()=>onValueChange?.(item.value)} className={cn('relative flex min-w-0 flex-1 flex-col items-center justify-center rounded-full px-row',value===item.value&&'glass-sel')}>{item.icon}{item.label}</button>)}
  </div>;
});

/** Material for Khor's domain controls that the SDK has no direct equivalent
 * for (closable/reorderable tabs and the held session deck). Selection and
 * gesture motion remain with those controls; Glass owns optics only. */
export const NavigationGlass=forwardRef<HTMLDivElement,ComponentProps<'div'>&{bare?:boolean;decoration?:boolean}>(function NavigationGlass({bare,decoration,children,className,...props},ref){
  const native=useNativeNavigationChrome();
  if(bare||native)return <div {...props} ref={ref} data-navigation-glass-native={native&&!bare||undefined} className={cn(!bare&&'glass',className)}>{children}</div>;
  if(decoration)return <div {...props} ref={ref} className={cn('relative isolate',className)}><GlassMaterial data-khor-glisse="navigation-decoration" data-navigation-glass-decoration aria-hidden="true" style={GLASS_DECORATION_STYLE}/>{children}</div>;
  if(children===undefined)return <GlassMaterial {...props} ref={ref} data-khor-glisse="business-navigation" className={className}/>;
  return <Glass {...props} ref={ref} data-khor-glisse="business-navigation" className={className}>{children}</Glass>;
});
