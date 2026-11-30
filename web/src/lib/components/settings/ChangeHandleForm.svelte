<script lang="ts">
	import { resolve } from "$app/paths";
	import { isHandle, type Did, type Handle } from "@atcute/lexicons/syntax";
	import type { OAuthUserAgent } from "@atcute/oauth-browser-client";
	import { createAction, createLoad } from "#lib/action.svelte.ts";
	import { canChangeHandle, HANDLE_TAKEN, handleDomains, updateHandle } from "#lib/api/handle.ts";
	import { createBobbinClient } from "#lib/api/client.ts";
	import { fetchMiniDoc } from "#lib/api/identity.ts";
	import { getAuth, handleResolver } from "#lib/auth.svelte.ts";
	import Button from "#lib/components/ui/Button.svelte";
	import ErrorAlert from "#lib/components/ui/Error.svelte";
	import Input from "#lib/components/ui/Input.svelte";
	import Toggle from "#lib/components/ui/Toggle.svelte";
	import CodeChip from "#lib/components/settings/CodeChip.svelte";
	import DrillDown from "#lib/components/settings/DrillDown.svelte";
	import SettingsBlock from "#lib/components/settings/SettingsBlock.svelte";
	import SettingsList from "#lib/components/settings/SettingsList.svelte";
	import FormRow from "#lib/components/settings/FormRow.svelte";
	import FormActions from "#lib/components/settings/FormActions.svelte";
	import Check from "$icon/check";
	import Cross from "$icon/cross";

	interface Props {
		agent: OAuthUserAgent | null;
		did: Did | null;
		handle: string | undefined;
		backHref: string;
		onsaved: (handle: Handle) => Promise<void>;
	}

	let { agent, did, handle: current, backHref, onsaved }: Props = $props();

	const VERIFY_DELAY_MS = 400;

	const auth = getAuth();
	const ungranted = $derived(agent ? !canChangeHandle(agent) : false);

	const domains = createLoad(async () => (agent ? handleDomains(agent) : null));
	const suffix = $derived(domains.data?.[0]);

	let ownDomainChosen = $state(false);
	const ownDomain = $derived(ownDomainChosen || domains.data?.length === 0);
	let value = $state("");

	const candidate = $derived(
		ownDomain ? value.trim().toLowerCase() : `${value.trim().toLowerCase()}${suffix ?? ""}`
	);
	const problem = $derived.by(() => {
		if (!value.trim()) return null;
		if (!isHandle(candidate))
			return ownDomain
				? "Enter a domain you own, like example.com."
				: "Use letters, digits, and hyphens, starting and ending with a letter or digit.";
		if (candidate === current) return "This is the current handle.";
		return null;
	});

	let verification = $state<{ handle: string; verified: boolean }>();
	const verified = $derived(verification?.handle === candidate && verification.verified);
	$effect(() => {
		const handle = candidate;
		const owner = did;
		if (!ownDomain || problem || !value.trim() || !owner) return;
		const controller = new AbortController();
		const timer = setTimeout(() => {
			handleResolver.resolve(handle as Handle, { signal: controller.signal }).then(
				(resolved) => (verification = { handle, verified: resolved === owner }),
				() => {
					if (!controller.signal.aborted) verification = { handle, verified: false };
				}
			);
		}, VERIFY_DELAY_MS);
		return () => {
			clearTimeout(timer);
			controller.abort();
		};
	});

	const ready = $derived(Boolean(value.trim()) && !problem && (!ownDomain || verified));

	const save = createAction(async () => {
		if (!agent) throw new Error("Your session is still loading. Try again.");
		if (!ownDomain) {
			// pdses sharing a domain only check their own accounts
			const ctx = createBobbinClient({ serviceUrl: auth.bobbinUrl });
			const holder = await fetchMiniDoc(ctx, candidate).catch(() => null);
			if (holder?.handle === candidate && holder.did !== did) throw new Error(HANDLE_TAKEN);
		}
		await updateHandle(agent, candidate as Handle);
		await onsaved(candidate as Handle);
	});

	const reauthorize = createAction(async () => {
		if (!auth.currentDid) return;
		await auth.signIn(auth.currentDid, `${location.pathname}${location.search}`);
	});
</script>

<DrillDown backLabel="Profile" {backHref} title="Change handle">
	{#if ungranted}
		<ErrorAlert label={reauthorize.error} />
		<SettingsBlock
			title="Authorize handle changes"
			description="Changing your handle was added after you signed in. Sign in again to allow Tangled to update it."
		>
			<Button variant="primary" loading={reauthorize.loading} onclick={reauthorize.run}>
				Sign in again
			</Button>
		</SettingsBlock>
	{:else}
		<form
			class="flex flex-col gap-md"
			onsubmit={(event) => {
				event.preventDefault();
				if (ready && !save.loading) void save.run();
			}}
		>
			<SettingsList padding="small">
				{#if suffix}
					<FormRow label="I have my own domain">
						<div class="flex sm:justify-end">
							<Toggle
								bind:checked={ownDomainChosen}
								aria-label="I have my own domain"
							/>
						</div>
					</FormRow>
				{/if}
				<FormRow label="Handle" for="handle">
					{#if ownDomain}
						<Input
							id="handle"
							bind:value
							placeholder="example.com"
							autocapitalize="none"
							spellcheck="false"
							error={!!problem}
						/>
					{:else}
						<Input
							id="handle"
							bind:value
							placeholder="handle"
							autocapitalize="none"
							spellcheck="false"
							error={!!problem}
							{suffix}
							suffixClass="self-stretch border-l border-border-default bg-background-muted px-xs py-2xs text-foreground-muted"
							class="gap-none overflow-hidden py-none pr-none"
						/>
					{/if}
				</FormRow>
			</SettingsList>

			{#if problem}
				<p class="typography-paragraph-small text-foreground-danger" role="alert">
					{problem}
				</p>
			{:else if ownDomain && value.trim() && did}
				<div class="flex flex-col gap-xs typography-paragraph-small text-foreground-muted">
					{#if verified}
						<p class="text-foreground-success">{candidate} points to this account.</p>
					{:else}
						<p>
							Point {candidate || "your domain"} at this account with either a DNS TXT record
							or a file, then wait for it to resolve:
						</p>
						<p class="flex flex-wrap items-center gap-xs">
							TXT <CodeChip>_atproto.{candidate}</CodeChip> with the value
							<CodeChip class="break-all">did={did}</CodeChip>
						</p>
						<p class="flex flex-wrap items-center gap-xs">
							or <CodeChip class="break-all"
								>https://{candidate}/.well-known/atproto-did</CodeChip
							>
							containing <CodeChip class="break-all">{did}</CodeChip>
						</p>
					{/if}
				</div>
			{/if}

			<ErrorAlert label={domains.error ?? save.error} />

			<FormActions>
				<Button href={resolve(backHref as "/")} icon={Cross}>Cancel</Button>
				<Button
					type="submit"
					variant="primary"
					icon={Check}
					disabled={!ready}
					loading={save.loading}
				>
					Save
				</Button>
			</FormActions>
		</form>
	{/if}
</DrillDown>
