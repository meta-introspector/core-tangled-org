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

	// the auto-run load can settle before the oauth agent hydrates (null result);
	// re-run ONCE when the agent becomes available so the claim/config resolve.
	let attemptedHydrationRetry = false;
	$effect(() => {
		if (
			auth.agent &&
			!attemptedHydrationRetry &&
			loaded.data === null &&
			!loaded.loading
		) {
			attemptedHydrationRetry = true;
			void loaded.run();
		}
	});

	// same-route navigation to a different repository resets the form and
	// reloads the claim/config for it
	let repoKey = $state("");
	$effect(() => {
		void Promise.resolve(data.repo).then((r) => {
			const key = r.repoDid ?? "";
			if (key && key !== repoKey) {
				repoKey = key;
				resetForm();
				void loaded.run();
			}
		});
	});

	// the canonical seed: what the form should show once the config is known
	type SiteForm = { branch: string; directory: string; type: "index" | "subpath" };
	const EMPTY_FORM: SiteForm = { branch: "", directory: "/", type: "subpath" };
	const seed = $derived.by((): SiteForm => {
		const config = loaded.data?.config;
		return {
			branch: config?.branch ?? "",
			directory: config?.dir ?? "/",
			type: (config?.isIndex ? "index" : "subpath") as "index" | "subpath"
		};
	});
	let form = $state<SiteForm>({ ...EMPTY_FORM });
	const dirty = $derived(JSON.stringify(form) !== JSON.stringify(seed));
	guardUnsavedChanges(() => dirty);
	const resetForm = () => {
		form.branch = EMPTY_FORM.branch;
		form.directory = EMPTY_FORM.directory;
		form.type = EMPTY_FORM.type;
	};
	const reset = () => {
		form.branch = seed.branch;
		form.directory = seed.directory;
		form.type = seed.type;
	};

	// seed the untouched form from the settled config
	$effect(() => {
		if (loaded.data !== null && loaded.data !== undefined) {
			if (JSON.stringify(form) === JSON.stringify(EMPTY_FORM)) {
				reset();
			}
		}
	});
	// unconfigured repos prefill the knot's default branch
	$effect(() => {
		if (
			loaded.data?.config === null &&
			loaded.data.defaultBranch &&
			form.branch === ""
		) {
			form.branch = loaded.data.defaultBranch;
		}
	});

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
			{#if auth.agent?.sub === repo.ownerDid && domain && loaded.data !== null}
				<SettingsSaveBar {dirty} onreset={reset} onsave={save.run} />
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

		{#if loaded.loading || !auth.agent || loaded.data === null}
		<SettingsList>
			<Bones capture={settingsSettingspanelContentSkeletonFixture} />
		</SettingsList>
{:else if auth.agent.sub !== repo.ownerDid}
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
						bind:value={form.branch}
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
					<Input bind:value={form.directory} placeholder="/" disabled={save.loading} class="w-full sm:w-80" />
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
							<Radio value="index" bind:group={form.type} name="site-type">Index site</Radio>
							<CodeChip class="w-fit">{domain}</CodeChip>
						</div>
						<div class="flex flex-col gap-2xs">
							<Radio value="subpath" bind:group={form.type} name="site-type"
								>Sub-path site</Radio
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
