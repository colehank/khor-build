/**
 * Adapted from Glisse 1.0.2 Combobox and its spring (MIT, Kelvin Zhang).
 * Public Glass/Input keep the installed SDK's material/optical lifecycle.
 * Additive slots: rich rows, literal input, multiple checks, actions and textarea.
 * Keyboard, positioning and spring curves are retained from the pinned source.
 * Private speculative warmup is omitted; only an open list has a spring.
 * See README.md and LICENSE in this directory before updating upstream.
 */
import {forwardRef,useCallback,useEffect,useId,useImperativeHandle,useLayoutEffect,useRef,useState} from 'react';
import {createPortal} from 'react-dom';
import {jsx,jsxs} from 'react/jsx-runtime';
import {Glass,Input} from 'glisse';
const cx=(...values)=>values.filter(Boolean).join(' ');
const useLayout=typeof document==='undefined'?useEffect:useLayoutEffect;
const check=()=>jsx('svg',{viewBox:'0 0 16 16',fill:'none',stroke:'currentColor',strokeWidth:1.75,strokeLinecap:'round',strokeLinejoin:'round',children:jsx('path',{d:'m3.5 8.5 3 3 6-7'})});
// A parent capsule already owns the field's glass and geometry. Keep the
// same native input/events and Combobox controller without another Input surface.
const EmbeddedField=forwardRef(function EmbeddedField({icon,trailing,className,onValueChange,value,size,clearable,...props},ref){
 return jsxs('div',{className:cx('khor-combobox-embedded',className),children:[icon&&jsx('span',{className:'lg-input-icon','aria-hidden':true,children:icon}),jsx('input',{...props,ref,value,onChange:event=>onValueChange?.(event.currentTarget.value)}),trailing&&jsx('span',{className:'lg-input-trailing',children:trailing})]});
});
const MultilineField=forwardRef(function MultilineField({icon,trailing,className,onValueChange,value,size,clearable,...props},ref){
 const input=useRef(null);useImperativeHandle(ref,()=>input.current);
 useLayout(()=>{const node=input.current;if(!node)return;const fit=()=>{node.style.height='auto';node.style.height=node.scrollHeight+'px';};fit();let width=node.clientWidth;const observer=new ResizeObserver(()=>{if(width!==node.clientWidth){width=node.clientWidth;fit();}});observer.observe(node);return()=>observer.disconnect();},[value]);
 return jsxs(Glass,{className:cx('lg-input',className),'data-size':size,children:[icon&&jsx('span',{className:'lg-input-icon','aria-hidden':true,children:icon}),jsx('textarea',{...props,ref:input,rows:1,value,onChange:event=>onValueChange?.(event.target.value),className:'lg-combobox-textarea'}),trailing&&jsx('span',{className:'lg-input-trailing',children:trailing})]});
});
const moving = /* @__PURE__ */ new Set();
let frame = 0;
let last = 0;
function advance(s, dt) {
	const x = s.value - s.target;
	const v = s.velocity;
	const half = s.damping / 2;
	const discriminant = half * half - s.stiffness;
	if (Math.abs(discriminant) < 1e-4) {
		const decay = Math.exp(-half * dt);
		const b = v + half * x;
		s.value = s.target + decay * (x + b * dt);
		s.velocity = decay * (v - half * b * dt);
	} else if (discriminant > 0) {
		const root = Math.sqrt(discriminant);
		const r1 = -half + root;
		const r2 = -half - root;
		const a = (v - r2 * x) / (r1 - r2);
		const b = x - a;
		s.value = s.target + a * Math.exp(r1 * dt) + b * Math.exp(r2 * dt);
		s.velocity = a * r1 * Math.exp(r1 * dt) + b * r2 * Math.exp(r2 * dt);
	} else {
		const omega = Math.sqrt(-discriminant);
		const decay = Math.exp(-half * dt);
		const cos = Math.cos(omega * dt);
		const sin = Math.sin(omega * dt);
		s.value = s.target + decay * (x * cos + (v + half * x) / omega * sin);
		s.velocity = decay * (v * cos - (half * v + s.stiffness * x) / omega * sin);
	}
}
function tick$2(time) {
	frame = 0;
	const dt = Math.min(.1, Math.max(0, (time - last) / 1e3));
	last = time;
	for (const s of moving) {
		advance(s, dt);
		if (Math.abs(s.value - s.target) < 1e-4 && Math.abs(s.velocity) < .001) {
			s.value = s.target;
			s.velocity = 0;
			moving.delete(s);
		}
		s.paint(s.value);
	}
	if (moving.size) frame = requestAnimationFrame(tick$2);
}
function prefersReducedMotion() {
	return matchMedia("(prefers-reduced-motion: reduce)").matches;
}
function createSpring(value, stiffness, damping, paint) {
	const s = {
		value,
		target: value,
		velocity: 0,
		stiffness,
		damping,
		paint
	};
	return {
		paint: () => paint(s.value),
		set(target, instant = false, velocity) {
			s.target = target;
			if (velocity !== void 0) s.velocity = velocity;
			if (instant || document.hidden || prefersReducedMotion()) {
				s.value = target;
				s.velocity = 0;
				moving.delete(s);
				paint(target);
				return;
			}
			moving.add(s);
					if (!frame) {
				last = Number(document.timeline?.currentTime ?? performance.now());
				frame = requestAnimationFrame(tick$2);
			}
		},
		tune(nextStiffness, nextDamping) {
			s.stiffness = nextStiffness;
			s.damping = nextDamping;
		},
		stop: () => {
			moving.delete(s);
		}
	};
}
function useControllable(value, defaultValue, onChange) {
	const [uncontrolled, setUncontrolled] = useState(defaultValue);
	const controlled = value !== void 0;
	const handler = useRef(onChange);
	useEffect(() => {
		handler.current = onChange;
	});
	const set = useCallback((next) => {
		if (!controlled) setUncontrolled(next);
		handler.current?.(next);
	}, [controlled]);
	return [controlled ? value : uncontrolled, set];
}
const GAP = 6;
/** The size the list starts out of the field at, of its own. */
const START = .5;
/** How far open the list is by the time its glass has faded in whole. */
const FADE = .5;
/** The spring the list opens and closes on, its stiffness and damping: quick, and straight to rest. */
const SPRING = [1296, 72];
/** How fast the list is thrown out of the field, in openings a second: moving from its first frame. */
const THROW = 8;
/** How far back towards the field the list goes as it closes, of an opening: it's faded out by there. */
const GIVE = .2;
const labelOf = (item) => item.label ?? item.value;
const holds = (item, text) => labelOf(item).toLowerCase().includes(text.trim().toLowerCase());
function Surface$1({at}) { return jsx(Glass,{ref:at,className:"lg-menu-surface","data-menu-frame":true,"data-khor-glisse":true,"aria-hidden":true}); }
/**
* A field of glass that lists what matches as it's typed in, to choose one
* of: the list is a card of glass under the field, or over it where there's
* more room.
*/
const Combobox = /* @__PURE__ */ forwardRef(function Combobox({ items, value: controlled, defaultValue = null, onValueChange, inputValue, onInputValueChange, filter = holds, empty = "No results", name, className, style, onKeyDown, onBlur, onClick, renderItem, allowCustom = false, keepOpen = false, selectedValues, onItemSelect, onOpenChange, openOnFocus = true, side, trailing, hideToggle = false, multiline = false, embedded = false, checkLeading = false, listNote, listMark, ...props }, forwardedRef) {
	const id = useId();
	const rootRef = useRef(null);
	const inputRef = useRef(null);
	const cardRef = useRef(null);
	const surfaceRef = useRef(null);
	const listRef = useRef(null);
	const plateRef = useRef(null);
	const litRef = useRef(false);
	const springRef = useRef(null);
	const placeRef = useRef(null);
	useImperativeHandle(forwardedRef, () => inputRef.current);
	const [value, setValue] = useControllable(controlled, defaultValue, onValueChange);
	const chosen = items.find((item) => item.value === value);
	const [text, setText] = useControllable(inputValue, chosen ? labelOf(chosen) : "", onInputValueChange);
	const [phase, setPhase] = useState("closed");
	const [typed, setTyped] = useState(false);
	const [active, setActive] = useState(null);
	const open = phase === "open" && !props.disabled && (items.length > 0 || empty != null);
    useEffect(()=>{onOpenChange?.(open);},[open,onOpenChange]);
	const mounted = phase !== "closed" && !props.disabled && (items.length > 0 || empty != null);
	const laid = useRef(void 0);
	if (!mounted) laid.current = void 0;
	else if (!laid.current) {
		const field = rootRef.current?.getBoundingClientRect();
		laid.current = field && {
			left: field.left,
			top: field.bottom + GAP,
			width: field.width
		};
	}
	const leavingList = useRef(null);
	const matches = typed && text.trim() ? items.filter((item) => filter(item, text)) : items;
    // Keep the visible rows while the SDK exit spring runs. Committing a
    // choice clears the query; expanding back to every item during that exit
    // exposes unrelated text and changes the closing surface's dimensions.
    if (phase === "open") leavingList.current = matches;
    if (phase === "closed") leavingList.current = null;
	const listed = phase === "leaving" ? leavingList.current ?? matches : matches;
	const reachable = listed.filter((item) => !item.disabled);
	const activeItem = open ? reachable.find((item) => item.value === active) : void 0;
	const optionId = (item) => `${id}-option-${items.findIndex(entry => entry.value === item.value)}`;
	const label = chosen ? labelOf(chosen) : null;
	const read = useRef({
		value,
		label
	});
	useEffect(() => {
		if (read.current.value === value && read.current.label === label) return;
		read.current = {
			value,
			label
		};
		if (!allowCustom && !onItemSelect && !open && text !== (label ?? "")) setText(label ?? "");
	});
	const latest = useRef({
		value,
		defaultValue,
		items,
		setValue,
		setText
	});
	latest.current = {
		value,
		defaultValue,
		items,
		setValue,
		setText
	};
	useEffect(() => {
		const input = inputRef.current;
		const form = input.form;
		if (!form) return;
		const reset = () => setTimeout(() => {
			const { value, defaultValue, items, setValue, setText } = latest.current;
			const item = items.find((item) => item.value === defaultValue);
			const label = item ? labelOf(item) : "";
			read.current = {
				value: defaultValue,
				label: item ? label : null
			};
			if (value !== defaultValue) setValue(defaultValue);
			setText(label);
			input.value = label;
			setTyped(false);
			setPhase((now) => now === "open" ? "leaving" : now);
		});
		form.addEventListener("reset", reset);
		return () => form.removeEventListener("reset", reset);
	}, []);
	const show = (at = chosen && !chosen.disabled ? chosen.value : null) => {
		setTyped(false);
		setActive(at);
		setPhase("open");
	};
	const leave = () => {
		setPhase((now) => now === "open" ? "leaving" : now);
		setTyped(false);
		if (allowCustom || onItemSelect) return;
		if (text.trim() === "") {
			if (value !== null) {
				read.current = {
					value: null,
					label: null
				};
				setValue(null);
			}
			if (text !== "") setText("");
		} else if (text !== (label ?? "")) setText(label ?? "");
	};
	const choose = (item) => {
        if(item.action){setPhase("leaving");onItemSelect?.(item.value);return;}

		read.current = {
			value: item.value,
			label: labelOf(item)
		};
		if (!onItemSelect && item.value !== value) setValue(item.value);
		if (!onItemSelect && !keepOpen && text !== labelOf(item)) setText(labelOf(item));
		setTyped(false);
		setPhase(keepOpen ? "open" : "leaving");
        onItemSelect?.(item.value);
	};
	const key = (event) => {
		onKeyDown?.(event);
		if (event.defaultPrevented || event.nativeEvent.isComposing || event.keyCode === 229) return;
        if(multiline && text.includes("\n") && active===null && !event.altKey && (event.key==="ArrowDown"||event.key==="ArrowUp"))return;
		if (event.key === "ArrowDown" || event.key === "ArrowUp") {
			event.preventDefault();
			const down = event.key === "ArrowDown";
			if (!open) {
				const all = items.filter((item) => !item.disabled);
				return show(chosen && !chosen.disabled ? chosen.value : (down ? all[0] : all[all.length - 1])?.value ?? null);
			}
			if (!reachable.length) return;
			const index = reachable.findIndex((item) => item.value === active);
			const next = index < 0 ? down ? 0 : reachable.length - 1 : (index + (down ? 1 : -1) + reachable.length) % reachable.length;
			setActive(reachable[next].value);
		} else if (event.key === "Enter") {
			if (!activeItem) return;
			event.preventDefault();
			choose(activeItem);
		} else if (event.key === "Escape") {
			if (!open) return;
			event.preventDefault();
			event.stopPropagation();
			leave();
		}
	};
	useEffect(() => {
		if (!mounted) return;
		const root = rootRef.current;
		const card = cardRef.current;
		if (typeof card.showPopover === "function" && !card.hasAttribute("popover")) {
			card.setAttribute("popover", "manual");
			try {
				card.showPopover();
			} catch {
				card.removeAttribute("popover");
			}
		}
		let over = null;
		const view = window.visualViewport;
		const place = () => {
			const field = root.getBoundingClientRect();
			const set = getComputedStyle(card);
			const found = card.getBoundingClientRect();
			const [dx, dy] = [found.left - parseFloat(set.left), found.top - parseFloat(set.top)].map((by) => Number.isFinite(by) ? by : 0);
			const [top, bottom] = view ? [view.offsetTop + dy, view.offsetTop + dy + view.height] : [0, innerHeight];
			const below = bottom - field.bottom - GAP - 8;
			const above = field.top - top - GAP - 8;
			over ??= side ? side === "top" : card.offsetHeight > below && above > below;
			card.dataset.side = over ? "top" : "bottom";
			card.style.left = `${field.left - dx}px`;
			card.style.width = `${field.width}px`;
			card.style.top = over ? "auto" : `${field.bottom + GAP - dy}px`;
			card.style.bottom = over ? `${(document.documentElement.clientHeight || innerHeight) - field.top + GAP + dy}px` : "auto";
			card.style.setProperty("--lg-combobox-room", `${Math.max(80, over ? above : below)}px`);
		};
		const fit = () => {
			over = null;
			place();
		};
		place();
		placeRef.current = place;
		addEventListener("scroll", place, true);
		addEventListener("resize", place);
		view?.addEventListener("resize", fit);
		view?.addEventListener("scroll", place);
		const surface = surfaceRef.current;
		const list = listRef.current;
		const clamp = (at) => Math.min(1, Math.max(0, at));
		let at = 0;
		let gone = null;
		const shape = createSpring(0, ...SPRING, (value) => {
			at = value;
			const t = clamp(value);
			const settled = value === 1;
			const fade = gone === null ? 1 : clamp((value - gone) / GIVE);
			const scale = settled ? "" : `scale(${START + .5 * t})`;
			surface.style.transform = scale;
			list.style.transform = scale;
			surface.style.opacity = String(clamp(t / FADE) * fade);
			list.style.opacity = String(clamp((t - .2) / .6) * fade * fade);
			list.style.filter = t === 1 ? "" : `blur(${4 * (1 - t)}px)`;
			if (card.dataset.phase === "leaving" && fade < .03) setPhase((now) => now === "leaving" ? "closed" : now);
		});
		const spring = {
			...shape,
			open: () => shape.set(1, false, at < .05 ? THROW : void 0),
			close() {
				gone = at - GIVE;
				shape.set(gone);
			}
		};
		springRef.current = spring;
		spring.paint();
		spring.open();
		return () => {
			spring.stop();
			springRef.current = null;
			placeRef.current = null;
			removeEventListener("scroll", place, true);
			removeEventListener("resize", place);
			view?.removeEventListener("resize", fit);
			view?.removeEventListener("scroll", place);
		};
	}, [mounted]);
	useEffect(() => {
		const spring = springRef.current;
		if (!spring) return;
		if (phase === "open") spring.open();
		else if (phase === "leaving") spring.close();
	}, [phase]);
	useEffect(() => placeRef.current?.(), [listed.length]);
	const activeId = activeItem ? optionId(activeItem) : void 0;
	useLayout(() => {
		const plate = plateRef.current;
		const row = plate && activeId ? document.getElementById(activeId) : null;
		if (!plate || !row) {
			if (plate) plate.style.opacity = "0";
			litRef.current = false;
			return;
		}
		const first = !litRef.current;
		litRef.current = true;
		plate.style.height = `${row.offsetHeight}px`;
		if (first) plate.style.transition = "none";
		plate.style.transform = `translateY(${row.offsetTop}px)`;
		plate.style.opacity = "1";
		if (first) {
			plate.offsetWidth;
			plate.style.transition = "";
		}
	}, [
		activeId,
		listed,
		mounted
	]);
	useEffect(() => {
		if (activeId) document.getElementById(activeId)?.scrollIntoView?.({ block: "nearest" });
	}, [activeId]);
	return /* @__PURE__ */ jsxs("div", {
		ref: rootRef,
		className: cx("lg-combobox", className),
        "data-combobox-no-toggle": hideToggle || undefined,
        "data-combobox-embedded": embedded || undefined,
		style,
		"data-disabled": props.disabled ? "" : void 0,
		children: [
			/* @__PURE__ */ jsx(embedded ? EmbeddedField : multiline ? MultilineField : Input, {
				ref: inputRef,
				role: "combobox",
				"aria-haspopup": "listbox",
				"aria-expanded": open,
				"aria-controls": open ? `${id}-list` : void 0,
				"aria-autocomplete": "list",
				"aria-activedescendant": activeId,
				autoComplete: "off",
				autoCorrect: "off",
				spellCheck: false,
				...props,
				className: "lg-combobox-field",
                trailing,
                clearable: false,
                onFocus: event=>{props.onFocus?.(event);if(openOnFocus&&!event.defaultPrevented&&!open)show();},
				value: text,
				onValueChange: (next) => {
					setText(next);
					setTyped(true);
					const matches = next.trim() ? items.filter((item) => filter(item, next)) : items;
					setActive(next.trim() ? matches.find((item) => !item.disabled)?.value ?? null : null);
					setPhase("open");
				},
				onKeyDown: key,
				onClick: (event) => {
					onClick?.(event);
					if (!open && !event.defaultPrevented) show();
				},
				onBlur: (event) => {
					onBlur?.(event);
					leave();
				}
			}),
			/* @__PURE__ */ !hideToggle && jsx("button", {
				type: "button",
				className: "lg-combobox-toggle",
				tabIndex: -1,
				"aria-label": "Show options",
				"aria-expanded": open,
				disabled: props.disabled,
				onMouseDown: (event) => event.preventDefault(),
				onClick: () => {
					inputRef.current?.focus();
					if (open) leave();
					else show();
				},
				children: /* @__PURE__ */ jsx("svg", {
					viewBox: "0 0 16 16",
					width: "16",
					height: "16",
					fill: "none",
					stroke: "currentColor",
					strokeWidth: "1.75",
					strokeLinecap: "round",
					strokeLinejoin: "round",
					"aria-hidden": true,
					children: /* @__PURE__ */ jsx("path", { d: "M4.5 6.5 8 10l3.5-3.5" })
				})
			}),
			name != null && /* @__PURE__ */ jsx("input", {
				type: "hidden",
				name,
				value: value ?? "",
				disabled: props.disabled
			}),
			mounted && createPortal(/* @__PURE__ */ jsxs("div", {
				ref: cardRef,
				className: "lg-combobox-card",
                ...listMark,
				"data-phase": phase,
				"data-lg-extent": "",
				style: laid.current,
				"data-theme": rootRef.current?.closest("[data-theme]")?.getAttribute("data-theme") ?? void 0,
				onMouseDown: (event) => event.preventDefault(),
				children: [/* @__PURE__ */ jsx(Surface$1, { at: surfaceRef }), /* @__PURE__ */ jsxs("div", {
					ref: listRef,
					id: `${id}-list`,
					role: "listbox",
					"aria-label": props["aria-label"],
					"aria-labelledby": props["aria-labelledby"],
					className: "lg-combobox-list",
					children: [
						/* @__PURE__ */ jsx("span", {
							ref: plateRef,
							className: "lg-menu-plate",
							"aria-hidden": true
						}),
						listed.map((item) => /* @__PURE__ */ jsxs("div", {
							id: optionId(item),
							role: "option",
							"aria-selected": item.checked ?? selectedValues?.includes(item.value) ?? item.value === value,
                            ...item.mark,
                            "data-combobox-action": item.action || undefined,
                            "data-combobox-group-start": item.groupStart || undefined,
							"aria-disabled": item.disabled || void 0,
							className: "lg-combobox-option",
							"data-active": activeItem === item ? "" : void 0,
							onPointerMove: () => !item.disabled && active !== item.value && setActive(item.value),
							onClick: () => !item.disabled && choose(item),
							children: [checkLeading && !item.action && jsx("span", {"data-choice-check-column":true,"aria-hidden":true,children:(item.checked ?? selectedValues?.includes(item.value) ?? item.value===value) && check()}), jsx("span", {className:"lg-combobox-label",children: renderItem ? renderItem(item) : labelOf(item) }), !checkLeading && !item.action && (item.checked ?? selectedValues?.includes(item.value) ?? item.value === value) && /* @__PURE__ */ jsx("svg", {
								viewBox: "0 0 16 16",
								width: "16",
								height: "16",
								fill: "none",
								stroke: "currentColor",
								strokeWidth: "1.75",
								strokeLinecap: "round",
								strokeLinejoin: "round",
								"aria-hidden": true,
								children: /* @__PURE__ */ jsx("path", { d: "m3.5 8.5 3 3 6-7" })
							})]
						}, item.value)),
						listNote && jsx("div", {className:"lg-combobox-empty",children:listNote}),
                        !listed.length && /* @__PURE__ */ jsx("div", {
							className: "lg-combobox-empty",
							children: empty
						})
					]
				})]
			}), rootRef.current?.closest("dialog") ?? document.body)
		]
	});
});

export {Combobox};
