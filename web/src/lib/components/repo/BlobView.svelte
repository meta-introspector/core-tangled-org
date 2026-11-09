<script lang="ts">
	import { isSample } from "#lib/components/ui/sample.ts";
	import { untrack } from "svelte";
	import type { SelectedLineRange } from "@pierre/diffs";
	import { goto } from "$app/navigation";
	import { page } from "$app/state";
	import type { ResolvedPathname } from "$app/types";
	import {
		hasRenderedView,
		hasTextView,
		type BlobKind,
		type BlobViewMode,
		type RepoBlobView
	} from "#lib/api/blob.ts";
	import BlobHeader from "#lib/components/repo/BlobHeader.svelte";
	import { languageForPath } from "#lib/components/repo/languageColors.ts";
	import LastCommitPanel from "#lib/components/repo/LastCommitPanel.svelte";
	import PierreFile from "#lib/components/repo/PierreFile.svelte";
	import { pageText } from "#lib/components/repo/pierre.ts";
	import { lineAnchor, parseLineAnchor } from "#lib/components/repo/lineAnchor.ts";
	import { baseName, fileHistoryHref } from "#lib/components/repo/urls.ts";
	import { createBlame, type BlameSource } from "#lib/components/repo/blame/request.svelte.ts";
	import Separator from "#lib/components/ui/Separator.svelte";
	import Button from "#lib/components/ui/Button.svelte";
	import Card from "#lib/components/ui/Card.svelte";
	import Markup from "#lib/components/ui/Markup.svelte";
	import type { MarkupContext } from "#lib/markup/paths.ts";
	import { safeHref } from "#lib/safeHref.ts";
	import { stuck } from "#lib/stuck.ts";
	import LineSearch from "#lib/components/lines/LineSearch.svelte";
	import { Finder } from "#lib/components/lines/finder.svelte.ts";
	import { findMatches, type LineMatch } from "#lib/components/lines/search.ts";

	interface Props {
		ownerHandle: string;
		repoName?: string;
		rawHref: ResolvedPathname;
		blob: RepoBlobView;
		markup: MarkupContext;
		// enry language name override, defaults to the extension guess
		language?: string | null;
		timeLabel?: string | null;
		blameSource?: BlameSource;
	}

	let {
		ownerHandle,
		repoName,
		rawHref,
		blob,
		markup,
		language,
		timeLabel = null,
		blameSource
	}: Props = $props();

	const historyHref = $derived(
		repoName ? fileHistoryHref(ownerHandle, repoName, blob.ref, blob.path) : null
	);
	const fileName = $derived(baseName(blob.path));
	// the xrpc doesn't name a language, fall back to the extension map
	const languageName = $derived(language ?? languageForPath(blob.path));

	// the view and blame live in the url (?view=, ?blame=1), so a link, a reload or Back
	// shows the file the way it was left. a link to another file carries neither, so each
	// new blob reads them again; a "rendered" view never applies to a plain code file
	const currentUrl = () => page.shallow?.url ?? page.url;
	type PageUrl = ReturnType<typeof currentUrl>;
	const viewFrom = (url: PageUrl, kind: BlobKind, fallback: BlobViewMode): BlobViewMode => {
		const requested = url.searchParams.get("view");
		if (requested === "code") return "code";
		if (requested === "rendered" && hasRenderedView(kind)) return "rendered";
		return fallback;
	};
	const blameFrom = (url: PageUrl) => url.searchParams.get("blame") === "1";

	let view = $state(untrack(() => viewFrom(currentUrl(), blob.kind, blob.defaultView)));
	let wrap = $state(false);
	let blame = $state(untrack(() => blameFrom(currentUrl())));

	let seeded = untrack(() => blob);
	$effect(() => {
		const next = blob;
		untrack(() => {
			if (next === seeded) return;
			seeded = next;
			view = viewFrom(currentUrl(), next.kind, next.defaultView);
			blame = blameFrom(currentUrl());
		});
	});

	const keepInUrl = () => {
		const url = new URL(currentUrl().href);
		if (view === blob.defaultView) url.searchParams.delete("view");
		else url.searchParams.set("view", view);
		if (blame) url.searchParams.set("blame", "1");
		else url.searchParams.delete("blame");
		// eslint-disable-next-line svelte/no-navigation-without-resolve
		void goto(`${url.pathname}${url.search}${location.hash}`, {
			shallow: true,
			replace: true,
			state: page.state
		});
	};

	// blame the commit these lines came from, not the branch name they were requested by: the
	// mirror can be a push behind the knot that served the file, and an immutable sha makes it
	// answer RefNotFound instead of blaming an older snapshot onto the rendered lines
	const blameRequest = createBlame({
		enabled: () => blame,
		source: () => blameSource,
		ref: () => blob.lastCommit?.hash ?? blob.ref,
		path: () => blob.path
	});

	const textViewActive = $derived(
		hasTextView(blob.kind) && view === "code" && !blob.fileTooLarge
	);

	let overflows = $state(false);

	// pierre renders into a shadow root, measure its scroller element
	// directly
	const measure = (host: HTMLElement | undefined) => {
		const scroller = host?.shadowRoot?.querySelector("[data-code]");
		overflows = scroller ? scroller.scrollWidth > scroller.clientWidth : false;
	};

	let selectedLines = $derived(parseLineAnchor(page.url.hash));
	let landed: string | undefined;
	const landing = (): string => `${blob.path}${lineAnchor(selectedLines)}`;

	const selectLines = (range: SelectedLineRange | null): void => {
		selectedLines = range;
		landed = landing();
		// eslint-disable-next-line svelte/no-navigation-without-resolve
		void goto(`${location.pathname}${location.search}${lineAnchor(range)}`, {
			shallow: true,
			replace: true,
			state: page.state
		});
	};

	const inSample = isSample();
	const scrollToSelection = (node: HTMLElement): void => {
		if (!selectedLines || landed === landing() || inSample) return;
		landed = landing();
		node.shadowRoot
			?.querySelector(`[data-line="${selectedLines.start}"]`)
			?.scrollIntoView({ block: "center" });
	};

	// rAF races pierre's async shiki pass, the measurement happens in
	// pierre's own post-render hook
	const onPostRender = (node: HTMLElement) => {
		measure(node);
		scrollToSelection(node);
	};

	// sveltekit reuses this component across [...path] navigations, drop the
	// previous file's measurement before pierre reports the new one
	$effect(() => {
		void blob.path;
		void blob.contents;
		overflows = false;
	});

	let codeHost: HTMLElement | undefined = $state();

	// keyed on the blob object so a new file never shows the last one's text
	let readBack = $state.raw<{ blob: RepoBlobView; text: string } | null>(null);
	const contents = $derived(blob.contents ?? (readBack?.blob === blob ? readBack.text : null));

	$effect(() => {
		const host = codeHost?.querySelector<HTMLElement>("diffs-container");
		const check = blob.contentsCheck;
		if (!host || !check || contents !== null) return;
		const read = blob;
		pageText(host, check, rawHref).then(
			(text) => (readBack = { blob: read, text }),
			() => undefined
		);
	});

	const copyChecked = (): string => {
		if (contents === null) throw new Error("file text unavailable");
		return contents;
	};

	$effect(() => {
		const host = codeHost;
		if (!host || wrap) return;
		const onResize = () => measure(host.querySelector("diffs-container") ?? undefined);
		window.addEventListener("resize", onResize);
		return () => window.removeEventListener("resize", onResize);
	});

	const showWrap = $derived(textViewActive && (overflows || wrap));

	const sourceLines = $derived(contents?.split("\n") ?? []);
	const finder = new Finder<LineMatch>((query) => findMatches(sourceLines, query));
	const searchable = $derived(textViewActive && contents !== null);
	const onkeydown = (event: KeyboardEvent) => {
		if (searchable) finder.onkeydown(event);
	};
</script>

<svelte:window {onkeydown} />

<Card padding="none" class="relative mx-auto w-full p-md">
	<BlobHeader
		path={blob.path}
		repo={repoName ? { ownerHandle, repoName, ref: blob.ref } : null}
		{rawHref}
		{historyHref}
		kind={blob.kind}
		language={languageName}
		sizeLabel={blob.sizeLabel}
		lines={blob.lines}
		{timeLabel}
		bind:view={
			() => view,
			(next) => {
				view = next;
				keepInUrl();
			}
		}
		bind:wrap
		bind:blame={
			() => blame,
			(next) => {
				blame = next;
				keepInUrl();
			}
		}
		{showWrap}
		showBlame={blameSource !== undefined}
		blameLoading={blameRequest.loading}
		blameError={blameRequest.error}
		copyText={blob.contentsCheck ? copyChecked : blob.contents}
		onsearch={searchable ? () => finder.show() : undefined}
	/>

	{#if blameRequest.error}
		<p role="alert" class="px-md py-xs text-foreground-danger">{blameRequest.error}</p>
	{/if}

	{#if blob.lastCommit && repoName}
		<LastCommitPanel {ownerHandle} {repoName} commit={blob.lastCommit} />
	{:else}
		<Separator class="my-md" />
	{/if}

	{#if blob.kind === "submodule" && blob.submodule}
		{@const submoduleHref = safeHref(blob.submodule.url)}
		<p class="text-center text-foreground-muted">
			This directory is a git submodule of
			<span class="text-foreground-default">{blob.submodule.url}</span>.
		</p>
		{#if submoduleHref}
			<div class="mt-sm flex justify-center">
				<Button href={submoduleHref} rel="ugc nofollow" size="small">Open submodule</Button>
			</div>
		{/if}
	{:else if blob.fileTooLarge}
		<p class="py-2xl text-center text-foreground-muted">This file is too large to render.</p>
		<div class="-mt-xl flex justify-center pb-2xl">
			<Button href={rawHref} size="small">View raw</Button>
		</div>
	{:else if blob.kind === "image" || (blob.kind === "svg" && view === "rendered")}
		<div class="text-center">
			<img
				src={rawHref}
				alt={blob.path}
				class="mx-auto h-auto max-w-full rounded-md border border-border-default"
			/>
		</div>
	{:else if blob.kind === "video"}
		<div class="text-center">
			<video
				controls
				class="mx-auto h-auto max-w-full rounded-md border border-border-default"
			>
				<source src={rawHref} />
			</video>
		</div>
	{:else if blob.kind === "markup" && view === "rendered" && blob.contents !== null}
		<Markup
			source={blob.contents}
			ctx={markup}
			document
			data-testid="renderedMarkdownBody"
			class="markup overflow-x-auto"
			plainClass="overflow-x-auto typography-monospace-small whitespace-pre text-foreground-default"
		/>
	{:else if contents !== null || blob.contentsCheck}
		{#if finder.open}
			<LineSearch
				label="Find in file"
				bind:query={finder.query}
				bind:input={finder.input}
				total={finder.matches.length}
				current={finder.current}
				onstep={(delta) => finder.step(delta)}
				onclose={() => finder.close()}
				class="sticky top-0 z-20 border-b border-border-default bg-background-default pb-sm data-stuck:pt-sm"
				{@attach stuck}
			/>
		{/if}
		<div bind:this={codeHost}>
			<PierreFile
				name={fileName}
				{contents}
				{wrap}
				{onPostRender}
				blame={blame ? blameRequest.runs : undefined}
				{selectedLines}
				onLineSelected={selectLines}
				matches={finder.matches}
				current={finder.current}
			/>
		</div>
	{:else}
		<p class="py-2xl text-center text-foreground-muted">
			Previews are not supported for this file type.
		</p>
	{/if}
</Card>
