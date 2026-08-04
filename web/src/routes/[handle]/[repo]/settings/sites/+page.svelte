<script lang="ts">
	import { resolve } from "$app/paths";
	import { page } from "$app/state";
	import { getAuth } from "$lib/auth.svelte";
	import { createAppviewClient } from "$lib/api/appview";
	import { ClientResponseError } from "$lib/api/client";
	import {
		getDomainClaim,
		getRepoSiteConfig,
		updateRepoSiteConfig,
		disableRepoSite,
		type RepoSiteConfig
	} from "$lib/api/sites";
	import { createLoad, createAction } from "$lib/action.svelte";
	import Button, { button } from "$lib/components/ui/Button.svelte";
	import Input from "$lib/components/ui/Input.svelte";
	import Radio from "$lib/components/ui/Radio.svelte";
	import Select from "$lib/components/ui/Select.svelte";
	import Toggle from "$lib/components/ui/Toggle.svelte";
	import Tag from "$lib/components/ui/Tag.svelte";
	import Skeleton from "$lib/components/ui/Skeleton.svelte";
	import ErrorAlert from "$lib/components/ui/Error.svelte";
	import SettingsEmpty from "$lib/components/settings/SettingsEmpty.svelte";
	import SettingsSection from "$lib/components/settings/SettingsSection.svelte";
	import SettingsList from "$lib/components/settings/SettingsList.svelte";
	import SettingsRow from "$lib/components/settings/SettingsRow.svelte";
	import SettingsSaveBar from "$lib/components/settings/SettingsSaveBar.svelte";
	import CodeChip from "$lib/components/settings/CodeChip.svelte";
	import Check from "$icon/check";
	import ExternalLink from "$icon/external-link";

	let { data } = $props();

	const auth = getAuth();
	const apiUrl = $derived(page.data.publicConfig?.apiUrl as string | undefined);
	const repoDid = $derived(data.repo.repoDid);

	const errMessage = (cause: unknown, fallback: string): string => {
		if (cause instanceof ClientResponseError) return cause.description || cause.error || fallback;
		return cause instanceof Error ? cause.message : fallback;
	};

	// load the repo's site config alongside the owner's domain claim: a claim is
	// required before a site can be configured, and it forms the live URL.
	type SiteState = { config: RepoSiteConfig | null; domain: string | null };
	const loaded = createLoad(async (): Promise<SiteState> => {
		const agent = auth.agent;
		const url = apiUrl;
		const did = repoDid;
		if (!agent || !url || !did) return { config: null, domain: null };
		const ctx = createAppviewClient({ apiUrl: url, agent });
		const [config, domain] = await Promise.all([
			getRepoSiteConfig(ctx, did),
			getDomainClaim(ctx)
		]);
		return { config, domain };
	}, (cause) => errMessage(cause, "Failed to load site configuration."));

	const domain = $derived(loaded.data?.domain ?? null);
	const config = $derived(loaded.data?.config ?? null);
	const deployed = $derived(config !== null);

	// the live URL reflects the saved config, not the in-progress form
	const liveLabel = $derived(
		domain && config ? (config.isIndex ? domain : `${domain}/${data.repo.name}`) : ""
	);
	const liveUrl = $derived(liveLabel ? `https://${liveLabel}` : "");

	type SiteForm = { branch: string; directory: string; type: "index" | "subpath" };
	const snapshot = (c: RepoSiteConfig | null): SiteForm =>
		c
			? { branch: c.branch, directory: c.dir, type: c.isIndex ? "index" : "subpath" }
			: { branch: data.repo.defaultBranch, directory: "/", type: "index" };

	let form = $state<SiteForm>(snapshot(null));
	let baseline = $state(JSON.stringify(snapshot(null)));
	// resync the form whenever server state (re)loads, discarding stale edits
	$effect(() => {
		const next = snapshot(loaded.data?.config ?? null);
		form = next;
		baseline = JSON.stringify(next);
	});

	const dirty = $derived(JSON.stringify(form) !== baseline);
	const reset = () => (form = JSON.parse(baseline));

	// no branch-list endpoint is wired to settings yet; offer the default and any
	// currently configured branch, matching the sibling settings pages.
	const branchOptions = $derived.by(() => {
		const names = new Set<string>([data.repo.defaultBranch]);
		if (config?.branch) names.add(config.branch);
		if (form.branch) names.add(form.branch);
		return [...names].map((b) => ({
			value: b,
			label: b === data.repo.defaultBranch ? `${b} (default)` : b
		}));
	});

	const subPath = $derived(domain ? `${domain}/${data.repo.name}` : "");

	const requireClient = () => {
		const agent = auth.agent;
		const url = apiUrl;
		const did = repoDid;
		if (!agent || !url || !did) throw new Error("You must own this repository to configure sites.");
		return { ctx: createAppviewClient({ apiUrl: url, agent }), did };
	};

	const save = createAction(async () => {
		const { ctx, did } = requireClient();
		await updateRepoSiteConfig(ctx, did, {
			branch: form.branch,
			dir: form.directory.trim() || "/",
			isIndex: form.type === "index"
		});
		await loaded.run();
	}, (cause) => errMessage(cause, "Failed to save site configuration."));

	const disable = createAction(async () => {
		const { ctx, did } = requireClient();
		await disableRepoSite(ctx, did);
		await loaded.run();
	}, (cause) => errMessage(cause, "Failed to disable site."));

	const confirmDisable = () => {
		if (disable.loading) return;
		if (!confirm("Disable this repository's site? It will no longer be served.")) return;
		void disable.run();
	};

	const actionError = $derived(save.error ?? disable.error);
	const userSitesHref = resolve("/settings/sites" as "/");
</script>

<div class="flex min-h-9 w-full items-center justify-between gap-4">
	<h1 class="typography-heading-2 text-foreground-default">Sites</h1>
	{#if !loaded.loading && domain}
		<SettingsSaveBar {dirty} onreset={reset} onsave={save.run} />
	{/if}
</div>

<div class="flex w-full flex-col gap-4">
	<p class="typography-paragraph-regular text-foreground-muted">
		Serve a static site directly from this repository. Choose a branch and the directory containing
		your <code class="typography-monospace-regular font-mono">index.html</code>.<br />
		Only repository owners can configure sites.
	</p>

	{#if loaded.error}
		<ErrorAlert label={loaded.error} />
	{/if}
	{#if actionError}
		<ErrorAlert label={actionError} />
	{/if}

	{#if loaded.loading}
		<SettingsList>
			{#each Array.from({ length: 3 }) as _, i (i)}
				<div class="flex w-full flex-col gap-2">
					<Skeleton class="h-4 w-32 rounded" />
					<Skeleton class="h-9 w-full max-w-80 rounded" />
				</div>
			{/each}
		</SettingsList>
	{:else if !domain}
		<SettingsEmpty
			message="Claim a sites domain in your account settings before configuring repository sites."
		/>
		<div>
			<Button icon={ExternalLink} href={userSitesHref}>Sites settings</Button>
		</div>
	{:else}
		{#if deployed}
			<div class="flex gap-2">
				<Tag color="success" icon={Check}>Live at {liveLabel}</Tag>
				<!-- plain anchor: the live site is outside the app, so it can't be a Button href -->
				<a href={liveUrl} rel="external noopener noreferrer" class={button()}>
					<span class="inline-flex min-w-0 items-center justify-center gap-[inherit]">
						<ExternalLink class="size-4 shrink-0" aria-hidden="true" />
						Open
					</span>
				</a>
			</div>
		{/if}

		<SettingsList>
			<SettingsRow title="Branch" description="The branch to build and deploy the site from." stack>
				<Select
					rich
					bind:value={form.branch}
					options={branchOptions}
					label="Branch"
					searchPlaceholder="Find a branch…"
					emptyLabel="No branch matches"
					class="w-full sm:w-80"
				/>
			</SettingsRow>

			<SettingsRow
				title="Deploy directory"
				description={[
					"Path within the repository that contains your index.html.",
					"Use / for the root, or a subdirectory like /docs."
				]}
				stack
			>
				<Input bind:value={form.directory} placeholder="/" class="w-full sm:w-80" />
			</SettingsRow>

			<SettingsRow
				title="Type"
				description={[
					"An index site is served at the root of your sites domain.",
					"A sub-path site is served under the repository name."
				]}
				align="start"
				stack
			>
				<div class="flex w-full flex-col gap-2 sm:w-80">
					<div class="flex flex-col gap-1">
						<Radio value="index" bind:group={form.type} name="site-type">Index site</Radio>
						<CodeChip class="w-fit">{domain}</CodeChip>
					</div>
					<div class="flex flex-col gap-1">
						<Radio value="subpath" bind:group={form.type} name="site-type">Sub-path site</Radio>
						<CodeChip class="w-fit">{subPath}</CodeChip>
					</div>
				</div>
			</SettingsRow>

			{#if deployed}
				<SettingsRow
					title="Disable site"
					description="Disables the site for this repository. The site will no longer be served."
				>
					<Toggle
						checked={false}
						disabled={disable.loading}
						onchange={confirmDisable}
						aria-label="Disable site"
					/>
				</SettingsRow>
			{/if}
		</SettingsList>
	{/if}
</div>
