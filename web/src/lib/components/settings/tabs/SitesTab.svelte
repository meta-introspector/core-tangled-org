<script lang="ts">
	import { page } from "$app/state";
	import { getAuth } from "#lib/auth.svelte.ts";
	import { createAppviewClient } from "#lib/api/appview.ts";
	import { ClientResponseError } from "#lib/api/client.ts";
	import { getDomainClaim, claimDomain, releaseDomain } from "#lib/api/sites.ts";
	import Button from "#lib/components/ui/Button.svelte";
	import Input from "#lib/components/ui/Input.svelte";
	import Tag from "#lib/components/ui/Tag.svelte";
	import ErrorAlert from "#lib/components/ui/Error.svelte";
	import ConfirmModal from "#lib/components/ui/ConfirmModal.svelte";
	import Bones from "#lib/components/ui/Bones.svelte";
	import settingsSettingspanelContentSkeletonFixture from "#lib/bones/settings-settingspanel--content-skeleton-fixture.bones.json";
	import SettingsEmpty from "#lib/components/settings/SettingsEmpty.svelte";
	import SettingsHeader from "#lib/components/settings/SettingsHeader.svelte";
	import SettingsToolbar from "#lib/components/settings/SettingsToolbar.svelte";
	import SettingsList from "#lib/components/settings/SettingsList.svelte";
	import SettingsRow from "#lib/components/settings/SettingsRow.svelte";
	import FormRow from "#lib/components/settings/FormRow.svelte";
	import DocsButton from "#lib/components/settings/DocsButton.svelte";
	import { createAction, createLoad } from "#lib/action.svelte.ts";
	import Globe from "$icon/globe";
	import Check from "$icon/check";
	import LinkBroken from "$icon/link-broken";
	import Plus from "$icon/plus";

	const auth = getAuth();
	const sitesUrl = $derived(page.data.publicConfig?.sitesUrl as string | undefined);
	const sitesDomain = $derived((page.data.publicConfig?.sitesDomain as string | undefined) ?? "");

	let subdomain = $state("");

	const subdomainValid = $derived.by(() => {
		const sub = subdomain.trim();
		return sub.length >= 1 && sub.length <= 63 && /^[a-z0-9]([a-z0-9-]*[a-z0-9])?$/.test(sub);
	});

	// prefer the xrpc error's message/name over a generic client error string.
	const errMessage = (err: unknown, fallback: string): string => {
		if (err instanceof ClientResponseError) return err.description || err.error || fallback;
		return err instanceof Error ? err.message : fallback;
	};
	const loaded = createLoad(
		async (): Promise<string | null> => {
			const agent = auth.agent;
			const url = sitesUrl;
			if (!agent || !url) return null;
			const ctx = createAppviewClient({ apiUrl: url, agent });
			return getDomainClaim(ctx);
		},
		(cause) => errMessage(cause, "Failed to load your sites domain.")
	);

	const claim = createAction(
		async (event: SubmitEvent) => {
			event.preventDefault();
			const agent = auth.agent;
			const url = sitesUrl;
			const sub = subdomain.trim();
			if (!agent || !url || !sub) return;
			const ctx = createAppviewClient({ apiUrl: url, agent });
			await claimDomain(ctx, `${sub}.${sitesDomain}`);
			subdomain = "";
			await loaded.run();
		},
		(cause) => errMessage(cause, "Failed to claim domain.")
	);

	const release = createAction(
		async () => {
			const agent = auth.agent;
			const url = sitesUrl;
			const domain = loaded.data;
			if (!agent || !url || !domain) return;
			const ctx = createAppviewClient({ apiUrl: url, agent });
			await releaseDomain(ctx, domain);
			await loaded.run();
		},
		(cause) => errMessage(cause, "Failed to release domain.")
	);
	const actionError = $derived(claim.error ?? release.error);
	const isPermanent = $derived(loaded.data?.endsWith(".tngl.sh") ?? false);

	let releaseConfirmOpen = $state(false);

	const confirmRelease = () => {
		if (!auth.agent || release.loading || !loaded.data || isPermanent) return;
		releaseConfirmOpen = true;
	};

	const releaseDomainClaim = async () => {
		await release.run();
		if (!release.error) releaseConfirmOpen = false;
	};
</script>

<SettingsHeader
	title="Sites"
	description="Claim a subdomain to serve static sites built from your repositories."
/>

<div class="flex w-full flex-col gap-md">
	<SettingsToolbar>
		{#snippet start()}
			<DocsButton href="https://docs.tangled.org/sites" />
		{/snippet}
	</SettingsToolbar>

	<ErrorAlert label={loaded.error} />
	{#if actionError}
		<ErrorAlert label={actionError} />
	{/if}

	{#if loaded.loading}
		<!-- stable-height skeleton row so the box doesn't collapse then expand -->
		<SettingsList>
			<Bones capture={settingsSettingspanelContentSkeletonFixture} />
		</SettingsList>
	{:else if loaded.data}
		<SettingsList>
			<SettingsRow icon={Globe} title={loaded.data} stack>
				{#snippet tags()}
					<Tag color="success" icon={Check}>Active</Tag>
					{#if isPermanent}
						<Tag color="inset">Permanent</Tag>
					{/if}
				{/snippet}
				{#if !isPermanent}
					<Button variant="danger" icon={LinkBroken} onclick={confirmRelease}
						>Release</Button
					>
				{/if}
			</SettingsRow>
		</SettingsList>
		<ConfirmModal
			bind:open={releaseConfirmOpen}
			title="Release domain?"
			description={`Release ${loaded.data}? This removes all site data served from it.`}
			confirmLabel="Release"
			loading={release.loading}
			onconfirm={releaseDomainClaim}
		/>
	{:else if loaded.data !== undefined}
		<form class="flex w-full flex-col gap-md" onsubmit={claim.run}>
			<FormRow
				label="Subdomain"
				description="Lowercase letters, digits, and hyphens; up to 63 characters, no leading or trailing hyphen."
			>
				<div class="flex items-center gap-xs">
					<Input
						bind:value={subdomain}
						placeholder="floo"
						suffix={sitesDomain ? `.${sitesDomain}` : undefined}
						disabled={claim.loading}
						maxlength={63}
						class="flex-1"
					/>
					<Button
						type="submit"
						variant="primary"
						icon={Plus}
						loading={claim.loading}
						disabled={!subdomainValid}
					>
						Claim
					</Button>
				</div>
			</FormRow>
			<SettingsEmpty message="No sites domain claimed yet" />
		</form>
	{/if}
</div>
