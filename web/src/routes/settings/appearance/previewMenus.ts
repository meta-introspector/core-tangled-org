export function previewMenus(doc: Document, inspecting: () => boolean) {
	const listeners = new AbortController();
	const options = { signal: listeners.signal, capture: true };
	const frame = doc.defaultView!;
	let open: { trigger: HTMLElement; panel: HTMLElement; mode: string | null } | undefined;

	function close(restoreFocus = false) {
		if (!open) return;
		const { panel, trigger, mode } = open;
		panel.hidePopover();
		panel.popover = mode;
		trigger.setAttribute("aria-expanded", "false");
		if (restoreFocus) trigger.focus({ preventScroll: true });
		open = undefined;
	}

	function toggle(event: Event) {
		if (event.defaultPrevented) return;
		const target = event.target as Element | null;
		const href = target?.closest?.('a[href^="#"]')?.getAttribute("href");
		const command = target?.closest?.('button[command="show-modal"]');
		const idForDialog = command?.getAttribute("commandfor") ?? href?.slice(1);
		const dialog = idForDialog ? doc.getElementById(idForDialog) : null;
		if (
			dialog?.localName === "dialog" &&
			(event.type === "click" ||
				(event.type === "keydown" && ["Enter", " "].includes((event as KeyboardEvent).key)))
		) {
			event.preventDefault();
			event.stopImmediatePropagation();
			(dialog as HTMLDialogElement).showModal();
			return;
		}
		if (open?.panel.contains(target)) {
			if (inspecting()) return;
			event.preventDefault();
			if (target?.closest(".tngl-menu-item")) close(true);
			return;
		}
		const trigger = target?.closest?.<HTMLElement>(
			'[aria-haspopup="menu"], [aria-haspopup="listbox"]'
		);
		const id = trigger?.getAttribute("popovertarget") ?? trigger?.getAttribute("aria-controls");
		const panel = id && doc.getElementById(id);
		if (!trigger || !panel || !panel.matches(".tngl-menu[popover]")) return;
		event.preventDefault();
		const wasOpen = trigger === open?.trigger;
		close();
		if (wasOpen || event.type === "auxclick") return;
		open = { panel, trigger, mode: panel.popover };
		// focusing the editor must not close the menu being inspected
		panel.popover = "manual";
		panel.showPopover();
		trigger.setAttribute("aria-expanded", "true");
		trigger.focus({ preventScroll: true });
	}

	frame.addEventListener("click", toggle, options);
	frame.addEventListener("auxclick", toggle, options);
	frame.addEventListener(
		"pointerdown",
		(event) => {
			const target = event.target as Node;
			if (open && !open.trigger.contains(target) && !open.panel.contains(target)) close();
		},
		options
	);
	frame.addEventListener(
		"keydown",
		(event) => {
			if (open && event.key === "Escape") {
				event.preventDefault();
				close(true);
			} else if (!inspecting() && open && event.key === "Tab") {
				close();
			} else if (
				(!open && (event.key === "ArrowDown" || event.key === "ArrowUp")) ||
				(inspecting() && (event.key === "Enter" || event.key === " "))
			) {
				toggle(event);
			}
		},
		options
	);
	frame.parent.addEventListener(
		"keydown",
		(event) => {
			if (event.key !== "Escape" || event.defaultPrevented) return;
			if (open) close();
			else doc.querySelector<HTMLDialogElement>("dialog:modal")?.close();
		},
		options
	);
	return () => {
		listeners.abort();
		close();
	};
}
