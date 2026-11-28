<script lang="ts">
	import { previewMenus } from "#routes/settings/appearance/previewMenus.ts";
	import { resolve } from "$app/paths";
	import {
		inspectable,
		inspectTarget,
		ruleTarget,
		type RuleTarget
	} from "#routes/settings/appearance/inspectTarget.ts";
	import {
		previewDestination,
		type PreviewPage
	} from "#routes/settings/appearance/previewPages.ts";

	interface Props {
		css: string;
		mode: "light" | "dark";
		inspect: boolean;
		allowExternal?: boolean;
		onsample?: (source: string, doc: Document) => void;
		view: PreviewPage;
		onnavigate: (view: PreviewPage) => void;
		activeSelector?: string;
		oninspect: (target: RuleTarget, style: CSSStyleDeclaration) => void;
	}
	let {
		css,
		mode,
		view,
		onnavigate,
		inspect,
		activeSelector,
		oninspect,
		onsample,
		allowExternal = false
	}: Props = $props();
	let hovered = $state<ReturnType<typeof inspectTarget>>();
	let badge = $state("");
	let frame = $state<HTMLIFrameElement>();
	const src = $derived(
		resolve("/settings/appearance/preview/[view]", { view }) +
			(allowExternal ? "?external=1" : "")
	);
	let loadedSrc = $state<string>();
	let loadedDoc = $state<Document>();
	const doc = $derived(
		loadedSrc === src && loadedDoc === frame?.contentDocument ? loadedDoc : undefined
	);
	let custom: HTMLStyleElement;
	function loaded(event: Event) {
		if (!frame || event.currentTarget !== frame) return;
		const next = frame.contentDocument;
		loadedSrc = src;
		loadedDoc = next?.querySelector(
			`[data-preview-page="${view}"][data-preview-external="${allowExternal}"]`
		)
			? next
			: undefined;
		if (!loadedDoc) return;
		custom = loadedDoc.createElement("style");
		const highlight = loadedDoc.createElement("style");
		highlight.textContent =
			"[data-theme-inspected] { outline: 2px solid var(--color-border-focus, #9581cf) !important; outline-offset: -2px !important; }";
		loadedDoc.head.append(custom, highlight);
	}

	$effect(() => {
		if (!doc) return;
		const listeners = new AbortController();
		const link = (event: Event) => {
			const anchor = (event.target as Element | null)?.closest?.("a[href]");
			if (!anchor || event.defaultPrevented) return;
			event.preventDefault();
			if (event.type !== "click") return;
			const href = anchor.getAttribute("href")!;
			if (href.startsWith("#")) {
				const target = doc?.getElementById(href.slice(1));
				if (target) doc?.defaultView?.scrollBy(0, target.getBoundingClientRect().top);
				return;
			}
			const dest = previewDestination(href, location.origin);
			if (dest) onnavigate(dest);
		};
		doc.addEventListener("click", link, { signal: listeners.signal });
		doc.addEventListener("auxclick", link, { signal: listeners.signal });
		return () => listeners.abort();
	});

	$effect(() => {
		if (doc) return previewMenus(doc, () => inspect);
	});

	$effect(() => {
		if (!doc) return;
		if (custom.textContent !== css) custom.textContent = css;
		doc.documentElement.dataset.theme = mode;
		doc.documentElement.classList.toggle("dark", mode === "dark");
		if (!onsample) return;
		const page = doc;
		const source = css;
		const report = onsample;
		const frame = requestAnimationFrame(() => report(source, page));
		return () => cancelAnimationFrame(frame);
	});

	$effect(() => {
		if (!doc || !inspect) return;
		const page = doc;
		const stopAttr = "data-theme-tabstop";
		for (const el of page.querySelectorAll<HTMLElement>(inspectable)) {
			if (el.tabIndex >= 0 || inspectTarget(el)?.element !== el) continue;
			el.setAttribute(stopAttr, el.getAttribute("tabindex") ?? "");
			el.tabIndex = 0;
		}
		const listeners = new AbortController();
		const options = { capture: true, signal: listeners.signal };
		const hit = (event: Event) => inspectTarget(event.target as Element | null);
		const enter = (event: Event) => {
			hovered = hit(event);
		};
		const leave = () => {
			hovered = undefined;
		};
		const suppress = (event: Event) => {
			event.preventDefault();
			event.stopImmediatePropagation();
		};
		doc.addEventListener("pointerover", enter, options);
		doc.addEventListener("focusin", enter, options);
		doc.addEventListener("pointerout", leave, options);
		doc.addEventListener("focusout", leave, options);
		doc.addEventListener("pointerdown", suppress, options);
		doc.addEventListener("auxclick", suppress, options);
		const choose = (event: Event) => {
			suppress(event);
			const target = hit(event);
			leave();
			if (target) {
				const style = getComputedStyle(target.element);
				oninspect(ruleTarget(target, style), style);
			}
		};
		doc.addEventListener("click", choose, options);
		doc.addEventListener(
			"keydown",
			(event) => {
				if ((event.key === "Enter" || event.key === " ") && hit(event)) choose(event);
			},
			options
		);
		return () => {
			listeners.abort();
			for (const el of page.querySelectorAll(`[${stopAttr}]`)) {
				const old = el.getAttribute(stopAttr);
				el.removeAttribute(stopAttr);
				if (old) el.setAttribute("tabindex", old);
				else el.removeAttribute("tabindex");
			}
			leave();
		};
	});

	$effect(() => {
		if (!doc) return;
		const selector = hovered?.selector ?? activeSelector;
		let matches: Element[] = [];
		if (selector) {
			try {
				matches = hovered ? [hovered.element] : Array.from(doc.querySelectorAll(selector));
			} catch {
				/* the selector may still be half typed */
			}
		}
		badge = matches.length ? (selector ?? "") : "";
		for (const node of matches) node.setAttribute("data-theme-inspected", "");
		if (!hovered && matches.length) {
			const height = doc.documentElement.clientHeight;
			const rects = Array.from(matches, (node) => node.getBoundingClientRect()).filter(
				(r) => r.width && r.height
			);
			// scrollIntoView would scroll the editor page too
			if (rects.length && !rects.some((r) => r.bottom > 0 && r.top < height)) {
				doc.defaultView?.scrollBy(0, rects[0].top - height / 3);
			}
		}
		return () => {
			for (const node of matches) node.removeAttribute("data-theme-inspected");
		};
	});
</script>

<div class="relative min-h-0 flex-1">
	{#key src}
		<iframe
			bind:this={frame}
			onload={loaded}
			{src}
			sandbox="allow-same-origin"
			title="Theme preview"
			class="block size-full rounded-md border border-border-default"
		></iframe>
	{/key}
	{#if !doc}
		<p
			role="status"
			class="absolute inset-0 grid place-items-center bg-background-default text-foreground-muted"
		>
			{loadedSrc === src ? "Could not load the preview." : "Loading preview…"}
		</p>
	{/if}
	{#if doc && badge}
		<span
			class="pointer-events-none absolute right-xs bottom-xs max-w-full truncate rounded-sm bg-background-default px-xs py-3xs typography-monospace-small text-foreground-default shadow-sm edge-ring-inset"
			>{badge}</span
		>
	{/if}
</div>
