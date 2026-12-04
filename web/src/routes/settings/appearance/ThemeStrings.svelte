<script lang="ts">
	import Download from "$icon/download";
	import Upload from "$icon/upload";
	import { onMount, untrack } from "svelte";
	import { page } from "$app/state";
	import { resolve } from "$app/paths";
	import { now as tidNow } from "@atcute/tid";
	import { getAuth } from "#lib/auth.svelte.ts";
	import { createAction } from "#lib/action.svelte.ts";
	import { createBobbinClient } from "#lib/api/client.ts";
	import { putTextString } from "#lib/api/strings.ts";
	import { validateCSS } from "#lib/customTheme.ts";
	import { readThemeString, THEME_FILENAME } from "#lib/components/strings/themeString.ts";
	import { stringHref } from "#lib/components/strings/urls.ts";
	import Button from "#lib/components/ui/Button.svelte";
	import CopyButton from "#lib/components/ui/CopyButton.svelte";
	import ErrorAlert from "#lib/components/ui/Error.svelte";
	import Field from "#lib/components/ui/Field.svelte";
	import Input from "#lib/components/ui/Input.svelte";
	import Modal from "#lib/components/ui/Modal.svelte";
	import Tooltip from "#lib/components/ui/Tooltip.svelte";

	let { css, onimport }: { css: string; onimport: (css: string) => void } = $props();

	const auth = getAuth();
	const stashKey = "tangled.appearance.publish-draft";
	let source = $state("");
	let loadOpen = $state(false);
	let publishOpen = $state(false);
	let loadError = $state("");
	let loginError = $state("");
	let pending = $state<AbortController>();
	const loginReturn = $derived(
		`${resolve("/settings/appearance")}${loginError ? "" : "?publish"}`
	);

	function toggleLoad(open: boolean) {
		loadOpen = open;
		loadError = "";
		if (!open) pending?.abort();
	}

	async function load(reference: string) {
		pending?.abort();
		const controller = new AbortController();
		const original = css;
		pending = controller;
		loadError = "";
		try {
			const imported = await readThemeString(reference, fetch, controller.signal);
			if (controller.signal.aborted) return;
			if (css !== original)
				throw new Error("Draft changed while loading. Select Load theme to try again.");
			loadOpen = false;
			onimport(imported);
		} catch (error) {
			if (!controller.signal.aborted)
				loadError = error instanceof Error ? error.message : String(error);
		} finally {
			if (pending === controller) pending = undefined;
		}
	}

	$effect(() => {
		const ref = page.url.searchParams.get("string");
		if (ref !== null) {
			source = ref;
			loadOpen = true;
			untrack(() => void load(ref));
		}
		return () => pending?.abort();
	});

	function stashDraft(event: MouseEvent) {
		try {
			sessionStorage.setItem(stashKey, validateCSS(css, true));
		} catch {
			event.preventDefault();
			loginError = "Could not save your draft for sign-in. Copy your CSS before continuing.";
		}
	}

	onMount(() => {
		if (!page.url.searchParams.has("publish") || page.url.searchParams.has("string")) return;
		try {
			const draft = sessionStorage.getItem(stashKey);
			if (draft !== null) {
				sessionStorage.removeItem(stashKey);
				onimport(validateCSS(draft, true));
				publishOpen = true;
			}
		} catch {
			publishOpen = true;
			loginError =
				"Could not restore your draft. Close this dialog to edit or paste your CSS.";
		}
	});

	const publish = createAction(async () => {
		const did = auth?.currentDid;
		if (!did) throw new Error("Sign in to publish your theme.");
		const contents = validateCSS(css, true);
		const agent = await auth.agentFor(did);
		const rkey = tidNow();
		await putTextString(agent, createBobbinClient({ serviceUrl: auth.bobbinUrl }), rkey, {
			name: THEME_FILENAME,
			description: "",
			contents
		});
		return { contents, did, href: stringHref(encodeURIComponent(did), rkey) };
	});
	const published = $derived(
		publish.data?.contents === css && publish.data.did === auth?.currentDid
			? publish.data.href
			: undefined
	);
</script>

<Tooltip content="Load theme from a string" delay={500} skipPointerDelay={false} group>
	<Button
		icon={Download}
		class="@max-narrow/theme-actions:w-(--btn-size) @max-narrow/theme-actions:px-0"
		aria-label="Load theme from a string"
		aria-haspopup="dialog"
		onclick={() => toggleLoad(true)}
	>
		<span class="@max-narrow/theme-actions:sr-only">Load theme</span>
	</Button>
</Tooltip>
<Tooltip content="Publish theme" delay={500} skipPointerDelay={false} group>
	<Button
		icon={Upload}
		class="@max-narrow/theme-actions:w-(--btn-size) @max-narrow/theme-actions:px-0"
		aria-label="Publish theme"
		aria-haspopup="dialog"
		onclick={() => {
			loginError = "";
			publishOpen = true;
		}}
	>
		<span class="@max-narrow/theme-actions:sr-only">Publish theme</span>
	</Button>
</Tooltip>

<Modal bind:open={() => loadOpen, toggleLoad} title="Load theme from a string">
	<form
		class="flex flex-col gap-md"
		onsubmit={(event) => {
			event.preventDefault();
			void load(source);
		}}
	>
		<Field
			label="String link or reference"
			subtitle="Use a Tangled string link, owner/rkey, or an at:// URI."
		>
			{#snippet children({ id })}
				<Input
					{id}
					bind:value={source}
					disabled={!!pending}
					placeholder="alice.example/3l7abc"
					autocapitalize="none"
					spellcheck={false}
				/>
			{/snippet}
		</Field>
		<ErrorAlert label={loadError} />
		<div class="flex flex-wrap justify-end gap-xs">
			<Button onclick={() => toggleLoad(false)}>Cancel</Button>
			<Button type="submit" variant="primary" loading={!!pending} disabled={!source.trim()}
				>Load theme</Button
			>
		</div>
	</form>
</Modal>

<Modal bind:open={publishOpen} title="Publish theme">
	<ErrorAlert label={loginError} />
	{#if !auth?.currentDid}
		<p>Sign in to publish your theme as a public string.</p>
		<div class="flex flex-wrap justify-end gap-xs">
			<CopyButton value={css} label="Copy CSS" showLabel />
			<Button
				variant="primary"
				href={resolve(`/login?return_url=${encodeURIComponent(loginReturn)}` as "/login")}
				onclick={loginError ? undefined : stashDraft}
				>{loginError ? "Sign in without draft" : "Sign in"}</Button
			>
		</div>
	{:else if published}
		<p role="status">Theme published.</p>
		<div class="flex flex-wrap justify-end gap-xs">
			<CopyButton
				value={new URL(published, page.url.origin).href}
				label="Copy link"
				showLabel
			/>
			<Button href={published}>View string</Button>
		</div>
	{:else}
		<p>This creates a public string with your CSS.</p>
		<ErrorAlert label={publish.error} />
		<div class="flex flex-wrap justify-end gap-xs">
			<Button disabled={publish.loading} onclick={() => (publishOpen = false)}>Cancel</Button>
			<Button variant="primary" loading={publish.loading} onclick={publish.run}
				>Publish</Button
			>
		</div>
	{/if}
</Modal>
