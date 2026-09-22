<script lang="ts">
	import { page } from "$app/state";
	import { guardUnsavedChanges } from "$lib/unsavedChanges";
	import { getAuth } from "$lib/auth.svelte";
	import { createAppviewClient } from "$lib/api/appview";
	import { ClientResponseError } from "$lib/api/client";
	import {
		getDomainClaim,
		getSiteConfig,
		updateSiteConfig,
		disableSite,
		type SiteConfig
	} from "$lib/api/sites";
	import Button, { button } from "$lib/components/ui/Button.svelte";
	import Input from "$lib/components/ui/Input.svelte";
	import Pending from "$lib/components/ui/Pending.svelte";
	import Radio from "$lib/components/ui/Radio.svelte";
	import Select from "$lib/components/ui/Select.svelte";
	import Bones from "$lib/components/ui/Bones.svelte";
	import settingsSettingspanelContentSkeletonFixture from "$lib/bones/settings-settingspanel--content-skeleton-fixture.bones.json";
	import Tag from "$lib/components/ui/Tag.svelte";
	import ErrorAlert from "$lib/components/ui/Error.svelte";
	import SettingsEmpty from "$lib/components/settings/SettingsEmpty.svelte";
	import SettingsHeader from "$lib/components/settings/SettingsHeader.svelte";
	import SettingsList from "$lib/components/settings/SettingsList.svelte";
	import SettingsRow from "$lib/components/settings/SettingsRow.svelte";
	import SettingsSaveBar from "$lib/components/settings/SettingsSaveBar.svelte";
	import CodeChip from "$lib/components/settings/CodeChip.svelte";
	import Check from "$icon/check";
	import ExternalLink from "$icon/external-link";
	import Unlink from "$icon/unlink";
	import Modal from "$lib/components/ui/Modal.svelte";
	import { createAction, createLoad } from "$lib/action.svelte";

	let { data } = $props();
	const auth = getAuth();
	const sitesUrl = $derived(page.data.publicConfig?.sitesUrl as string | undefined);
	const owner = $derived(data.access.canAdminister);

	const errMessage = (err: unknown, fallback: string): string => {
		if (err instanceof ClientResponseError) return err.description || err.error || fallback;
		return err instanceof Error ? err.message : fallback;
	};

	interface SitesState {
		domain: string | null;
		config: SiteConfig | null;
		defaultBranch: string | null;
	}

	const loaded = createLoad(
		async (): Promise<SitesState | null> => {
			const agent = auth.agent;
			const url = sitesUrl;
			const repo = await data.repo;
			if (!agent || !url || !repo.repoDid) return null;
			const ctx = createAppviewClient({ apiUrl: url, agent });
			const defaultBranch = repo.git?.defaultBranch;
			const [domain, config] = await Promise.all([
				getDomainClaim(ctx),
				getSiteConfig(ctx, repo.repoDid)
			]);
			return {
				domain,
				config,
				defaultBranch: typeof defaultBranch === "string" ? defaultBranch : null
			};
		},
		(cause) => errMessage(cause, "Failed to load site configuration.")
	);

	// createLoad reruns on auth.agent, sitesUrl and data.repo, so the panel needs no
	// retry of its own: while the agent is null the load returns null and the skeleton holds
	type SiteForm = { branch: string; directory: string; type: "index" | "subpath" };
	// the settled config is the one seed; an unconfigured repo prefills the knot default
	const current = $derived.by((): SiteForm => {
		const config = loaded.data?.config;
		return {
			branch: config?.branch ?? loaded.data?.defaultBranch ?? "",
			directory: config?.dir ?? "/",
			type: (config?.isIndex ? "index" : "subpath") as "index" | "subpath"
		};
	});
	let picked = $state<SiteForm>();
	const form = $derived(picked ?? current);
	const sameForm = (a: SiteForm, b: SiteForm) =>
		a.branch === b.branch && a.directory === b.directory && a.type === b.type;
	// an unconfigured repo has a pending change: saving the prefilled branch is what
	// creates the site, so the save bar is live before the first edit
	const unconfigured = $derived(loaded.data?.config === null);
	const dirty = $derived(picked !== undefined ? !sameForm(picked, current) : unconfigured);
	// a prefilled unconfigured form loses nothing, so only real edits block leaving
	guardUnsavedChanges(() => picked !== undefined && !sameForm(picked, current));
	const pick = (patch: Partial<SiteForm>) => (picked = { ...form, ...patch });
	const reset = () => (picked = undefined);

	const branches = $derived.by(() => {
		const options: { value: string; label?: string }[] = [];
		if (form.branch) {
			options.push({ value: form.branch });
		} else if (loaded.data?.defaultBranch) {
			options.push({ value: loaded.data.defaultBranch });
		}
		return options;
	});

	const save = createAction(
		async () => {
			const agent = auth.agent;
			const url = sitesUrl;
			const repo = await data.repo;
			const branch = form.branch.trim();
			if (!agent || !url || !repo.repoDid || !repo.rkey || !repo.knot || !branch) return;
			const ctx = createAppviewClient({ apiUrl: url, agent });
			await updateSiteConfig(ctx, {
				repoDid: repo.repoDid,
				name: repo.name,
				rkey: repo.rkey,
				knot: repo.knot,
				branch,
				dir: form.directory,
				isIndex: form.type === "index"
			});
			await loaded.run();
			reset();
		},
		(cause) => errMessage(cause, "Failed to save site configuration.")
	);

	const disable = createAction(
		async () => {
			const agent = auth.agent;
			const url = sitesUrl;
			const repo = await data.repo;
			if (!agent || !url || !repo.repoDid) return;
			const ctx = createAppviewClient({ apiUrl: url, agent });
			await disableSite(ctx, repo.repoDid);
			await loaded.run();
		},
		(cause) => errMessage(cause, "Failed to disable site.")
	);

	let disableConfirmOpen = $state(false);

	const confirmDisable = () => {
		if (!loaded.data?.domain || disable.loading) return;
		disableConfirmOpen = true;
	};
</script>

<Pending>
	{#snippet skeleton()}
		<Bones capture={settingsSettingspanelContentSkeletonFixture} />
	{/snippet}
	{@const repo = await data.repo}
	{@const domain = loaded.data?.domain ?? null}
	{@const config = loaded.data?.config ?? null}

	<SettingsHeader title="Sites">
		{#snippet action()}
			{#if owner && domain && loaded.data !== null}
				<SettingsSaveBar {dirty} saving={save.loading} onreset={reset} onsave={save.run} />
			{/if}
		{/snippet}
	</SettingsHeader>

	<div class="flex w-full flex-col gap-md">
		<p class="typography-paragraph-regular text-foreground-muted">
			Serve a static site directly from this repository. Choose a branch and the directory
			containing your <code class="typography-monospace-regular">index.html</code>.<br />
			This settings panel is limited to the repository owner (the service itself does not
			re-verify repository ownership).
		</p>
	</div>

	{@const actionError = save.error ?? disable.error}

		{#if loaded.loading || loaded.data === null}
		<SettingsList>
			<Bones capture={settingsSettingspanelContentSkeletonFixture} />
		</SettingsList>
{:else if !owner}
		<SettingsEmpty message="The sites settings panel is limited to the repository owner." />
	{:else if loaded.error}
		<ErrorAlert label={loaded.error} />
	{:else if !domain}
		<div class="flex w-full flex-col gap-md">
			<SettingsEmpty
				message="Claim a subdomain for this account before assigning it to repositories."
			/>
			<div class="w-fit">
				<Button href="/settings/sites" icon={ExternalLink}>Claim a domain</Button>
			</div>
		</div>
	{:else}
		<div class="flex w-full flex-col gap-md">
			{#if actionError}
				<ErrorAlert label={actionError} />
			{/if}
			{#if config}
				<div class="flex gap-xs">
					<Tag data-testid="siteLiveTag" data-domain={domain} color="success" icon={Check}
						>Live at {domain}</Tag
					>
					<a
						class={button()}
						href={`https://${domain}${form.type === "subpath" ? `/${repo.name}` : ""}`}
						target="_blank"
						rel="noreferrer"
					>
						Open
					</a>
				</div>
			{/if}

			<SettingsList>
				<SettingsRow
					title="Branch"
					description="The branch to deploy the site from."
					stack
				>
					<Select
						rich
						bind:value={() => form.branch, (value) => pick({ branch: value })}
						options={branches}
						label="Branch"
						searchPlaceholder="Find a branch…"
						emptyLabel="No branch matches"
						disabled={save.loading}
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
					<Input
						bind:value={() => form.directory, (value) => pick({ directory: value })}
						placeholder="/"
						disabled={save.loading}
						class="w-full sm:w-80"
					/>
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
					<div class="flex w-full flex-col gap-xs sm:w-80">
						<div class="flex flex-col gap-2xs">
							<Radio
								value="index"
								group={form.type}
								onchange={() => pick({ type: "index" })}
								name="site-type">Index site</Radio
							>
							<CodeChip class="w-fit">{domain}</CodeChip>
						</div>
						<div class="flex flex-col gap-2xs">
							<Radio
								value="subpath"
								group={form.type}
								onchange={() => pick({ type: "subpath" })}
								name="site-type">Sub-path site</Radio
							>
							<CodeChip class="w-fit">{domain}/{repo.name}</CodeChip>
						</div>
					</div>
				</SettingsRow>

				{#if config}
					<SettingsRow
						title="Disable site"
						description="Disables the site for this repository. The site will no longer be served."
						stack
					>
						<Button
							variant="danger"
							icon={Unlink}
							loading={disable.loading}
							disabled={save.loading}
							onclick={confirmDisable}
						>
							Disable
						</Button>
					</SettingsRow>
				{/if}
			</SettingsList>
		</div>
	{/if}
</Pending>

<Modal bind:open={disableConfirmOpen} title="Disable this site?" titleIcon={Unlink}>
	<p class="text-foreground-muted">
		This removes the deployed files and the site will no longer be served from
		{loaded.data?.domain}.
	</p>

	{#snippet footer()}
		<Button
			variant="default"
			class="flex-1"
			disabled={disable.loading}
			onclick={() => (disableConfirmOpen = false)}
		>
			Cancel
		</Button>
		<Button
			variant="danger"
			icon={Unlink}
			class="flex-1"
			loading={disable.loading}
			onclick={async () => {
				await disable.run();
				if (!disable.error) disableConfirmOpen = false;
			}}
		>
			Disable
		</Button>
	{/snippet}
</Modal>
