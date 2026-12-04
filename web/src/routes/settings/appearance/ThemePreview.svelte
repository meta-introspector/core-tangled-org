<script lang="ts">
	import { previewMenus } from "#routes/settings/appearance/previewMenus.ts";
	import { resolve } from "$app/paths";
	import { hasThemeImport } from "#lib/customTheme.ts";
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
	type PreviewFrame = {
		src: string;
		element: HTMLIFrameElement;
		doc: Document;
		highlight: HTMLStyleElement;
	};
	type ThemedFrame = PreviewFrame & { style: HTMLStyleElement; external: boolean };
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
	const src = $derived(
		resolve("/settings/appearance/preview/[view]", { view }) +
			(allowExternal ? "?external=1" : "")
	);
	let pending = $state.raw<PreviewFrame>();
	let shown = $state.raw<ThemedFrame>();
	let failed = $state.raw<{ src: string; element: HTMLIFrameElement }>();
	let backdrop = $state.raw<{ background: string; foreground: string }>();
	// A permission change must discard the previous iframe, even while the next one loads.
	const visible = $derived(
		shown && shown.external === allowExternal && shown.element.isConnected ? shown : undefined
	);
	const active = $derived(visible?.src === src ? visible : undefined);
	const doc = $derived(active?.doc);
	const failedToLoad = $derived(failed?.src === src && failed.element.isConnected);
	const frames = $derived(visible && visible.src !== src ? [visible.src, src] : [src]);

	function loaded(event: Event, frameSrc: string) {
		const element = event.currentTarget as HTMLIFrameElement;
		if (frameSrc !== src || !element.isConnected) return;
		const next = element.contentDocument;
		if (shown?.element === element && shown.doc !== next) shown = undefined;
		if (
			!next?.querySelector(
				`[data-preview-page="${view}"][data-preview-external="${allowExternal}"]`
			)
		) {
			failed = { src: frameSrc, element };
			pending = undefined;
			return;
		}
		failed = undefined;
		const highlight = next.createElement("style");
		highlight.textContent =
			"[data-theme-inspected] { outline: 2px solid var(--color-border-focus, #9581cf) !important; outline-offset: -2px !important; }";
		next.head.append(highlight);
		pending = { src: frameSrc, element, doc: next, highlight };
	}

	function setMode(page: Document, appearance: "light" | "dark") {
		page.documentElement.dataset.theme = appearance;
		page.documentElement.classList.toggle("dark", appearance === "dark");
	}

	$effect(() => {
		const next = pending;
		if (!next || next.src !== src || !next.element.isConnected) return;
		const style = next.doc.createElement("style");
		const suppressTransitions = next.doc.createElement("style");
		suppressTransitions.textContent = "*, *::before, *::after { transition: none !important; }";
		const external = allowExternal;
		const listeners = new AbortController();
		let revealed = false;
		const reveal = () => {
			if (revealed || pending !== next || next.src !== src || !next.element.isConnected)
				return;
			// Resolve the draft's colors before restoring transitions and revealing the frame.
			void next.doc.body.offsetHeight;
			suppressTransitions.remove();
			revealed = true;
			shown = { ...next, style, external };
			pending = undefined;
		};
		const imports = external && hasThemeImport(css);
		if (imports) {
			const options = { signal: listeners.signal };
			style.addEventListener("load", reveal, options);
			style.addEventListener("error", reveal, options);
		}
		setMode(next.doc, mode);
		style.textContent = css;
		next.highlight.before(style, suppressTransitions);
		if (!imports) reveal();
		return () => {
			listeners.abort();
			suppressTransitions.remove();
			if (!revealed) style.remove();
		};
	});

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
		if (!active) return;
		const { doc: page, style } = active;
		const source = css;
		const report = onsample;
		const sample = () => {
			const canvas = getComputedStyle(page.body);
			backdrop = {
				background:
					canvas.getPropertyValue("--color-background-canvas").trim() ||
					canvas.backgroundColor,
				foreground:
					canvas.getPropertyValue("--color-foreground-default").trim() || canvas.color
			};
			report?.(source, page);
		};
		const frame = requestAnimationFrame(sample);
		if (allowExternal) style.addEventListener("load", sample);
		if (style.textContent !== source) style.textContent = source;
		setMode(page, mode);
		return () => {
			cancelAnimationFrame(frame);
			style.removeEventListener("load", sample);
		};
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
	{#each frames as frameSrc (frameSrc)}
		{@const shownHere = visible?.src === frameSrc}
		<iframe
			onload={(event) => loaded(event, frameSrc)}
			src={frameSrc}
			sandbox="allow-same-origin"
			title={shownHere || !visible ? "Theme preview" : "Loading theme preview"}
			inert={!shownHere || !active}
			class="absolute inset-0 size-full border-0"
			class:invisible={!shownHere}
		></iframe>
	{/each}
	{#if !doc}
		<p
			role="status"
			class={visible && !failedToLoad
				? "sr-only"
				: "absolute inset-0 grid place-items-center bg-background-default text-foreground-muted"}
			style:background-color={backdrop?.background}
			style:color={backdrop?.foreground}
		>
			{failedToLoad ? "Could not load the preview. Try another page." : "Loading preview…"}
		</p>
	{/if}
	{#if doc && badge}
		<span
			class="pointer-events-none absolute right-xs bottom-xs max-w-full truncate rounded-sm bg-background-default px-xs py-3xs typography-monospace-small text-foreground-default shadow-sm edge-ring-inset"
			>{badge}</span
		>
	{/if}
</div>
