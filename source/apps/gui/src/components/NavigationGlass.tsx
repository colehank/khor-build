import {forwardRef,type ComponentProps} from 'react';
import {Glass,TabBar,type TabBarProps} from 'glisse';
import {useNativeNavigationChrome} from '@/hooks/use-native-navigation-chrome';
export {useNativeNavigationChrome} from '@/hooks/use-native-navigation-chrome';
import {cn} from '@/lib/utils';

/** SDK selection and spring motion own ordinary navigation. Native transparent
 * windows keep their platform material instead of painting a second backdrop. */
export const NavigationTabs=forwardRef<HTMLDivElement,TabBarProps>(function NavigationTabs({items,value,defaultValue,link,onValueChange,className,...props},ref){
  const native=useNativeNavigationChrome();
  if(!native)return <TabBar {...props} ref={ref} data-khor-glisse="tab-bar" items={items} value={value} defaultValue={defaultValue} link={link} onValueChange={onValueChange} className={className}/>;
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
  if(decoration)return <div {...props} ref={ref} className={cn('relative isolate',className)}><Glass data-khor-glisse="navigation-decoration" data-navigation-glass-decoration aria-hidden="true" style={{position:'absolute',inset:0,borderRadius:'inherit',zIndex:-1,pointerEvents:'none'}}/>{children}</div>;
  return <Glass {...props} ref={ref} data-khor-glisse="business-navigation" className={className}>{children}</Glass>;
});
