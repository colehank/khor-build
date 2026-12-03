import { useLayoutEffect, useRef, useState } from "react";
import { GlassCircle } from "@/components/Glass";
import { IconArrow } from "@/components/icons";
import { gui } from "@/gen/catalog";

/** Sits at the end of a list, with its control floating inside that scrollport. */
export function ScrollToTop() {
  const anchor = useRef<HTMLDivElement>(null);
  const scroller = useRef<HTMLElement | null>(null);
  const [visible, setVisible] = useState(false);
  useLayoutEffect(() => {
    const parent = anchor.current?.parentElement;
    if (!parent) return;
    const update = () => {
      const box = scroller.current;
      setVisible(!!box && box.clientHeight > 0 && box.scrollTop > box.clientHeight);
    };
    const disconnect = () => {
      const box = scroller.current;
      if (!box) return;
      box.removeEventListener("scroll", update);
      if (box !== parent) resize.unobserve(box);
    };
    // A responsive file tree can hand scrolling to the panel containing it.
    const connect = () => {
      let box: HTMLElement | null = parent;
      while (box && !/^(auto|scroll)$/.test(getComputedStyle(box).overflowY)) box = box.parentElement;
      if (box !== scroller.current) {
        disconnect();
        scroller.current = box;
        box?.addEventListener("scroll", update, { passive: true });
        if (box && box !== parent) resize.observe(box);
      }
      update();
    };
    const resize = new ResizeObserver(connect);
    resize.observe(parent);
    connect();
    return () => {
      disconnect();
      resize.disconnect();
      scroller.current = null;
    };
  }, []);

  return <div ref={anchor} className="pointer-events-none sticky bottom-in z-10 h-0 shrink-0 [overflow-anchor:none]">
    {visible && <GlassCircle data-scroll-return data-scroll-to-top aria-label={gui.to_top} tipSide="top"
      className="pointer-events-auto absolute right-row bottom-0" onClick={event => {
        const box = scroller.current;
        if (!box) return;
        if (event.detail === 0) {
          if (!box.hasAttribute("tabindex")) {
            box.tabIndex = -1;
            box.addEventListener("blur", () => box.removeAttribute("tabindex"), { once: true });
          }
          box.focus({ preventScroll: true });
        }
        box.scrollTo({ top: 0, behavior: matchMedia("(prefers-reduced-motion: reduce)").matches ? "instant" : "smooth" });
      }}>
      <IconArrow to="up" />
    </GlassCircle>}
  </div>;
}
