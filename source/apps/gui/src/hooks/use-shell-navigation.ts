import { useLayoutEffect, useState, type RefObject } from "react";
import type { SettingsLeave } from "@/views/more/settings-chrome";
import { ShellNavigation } from "@/lib/shell-navigation";

export function useShellNavigation(guard: RefObject<SettingsLeave | null>) {
  const [navigation] = useState(() => new ShellNavigation(() => guard.current));
  useLayoutEffect(() => {
    navigation.activate();
    return () => navigation.dispose();
  }, [navigation]);
  return { requestNavigation: navigation.request, deferNavigation: navigation.defer };
}
