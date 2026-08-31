<script lang="ts">
	import Button from "$lib/components/ui/Button.svelte";
	import Input from "$lib/components/ui/Input.svelte";
	import Pending from "$lib/components/ui/Pending.svelte";
	import Radio from "$lib/components/ui/Radio.svelte";
	import Select from "$lib/components/ui/Select.svelte";
	import Bones from "$lib/components/ui/Bones.svelte";
	import settingsSettingspanelContentSkeletonFixture from "$lib/bones/settings-settingspanel--content-skeleton-fixture.bones.json";
	import Toggle from "$lib/components/ui/Toggle.svelte";
	import Tag from "$lib/components/ui/Tag.svelte";
	import SettingsEmpty from "$lib/components/settings/SettingsEmpty.svelte";
	import SettingsSection from "$lib/components/settings/SettingsSection.svelte";
	import SettingsList from "$lib/components/settings/SettingsList.svelte";
	import SettingsRow from "$lib/components/settings/SettingsRow.svelte";
	import SettingsSaveBar from "$lib/components/settings/SettingsSaveBar.svelte";
	import CodeChip from "$lib/components/settings/CodeChip.svelte";
	import Check from "$icon/check";
	import ExternalLink from "$icon/external-link";
	import Settings2 from "$icon/settings-2";
	import Separator from "$lib/components/ui/Separator.svelte";

	let { data } = $props();

	const domain = "user.tngl.sh";

	// mocked — sites config is backed by G7 and has no write path here. Rendering
	// the deployed state so the live-status pair and Disable row are visible; an
	// undeployed repo drops both, as in the first Figma frame.
	const deployed = true;

	const initial = {
		branch: "main",
		directory: "/",
		type: "index" as "index" | "subpath",
		disabled: false
	};
	let form = $state({ ...initial });
	const dirty = $derived(JSON.stringify(form) !== JSON.stringify(initial));
	const reset = () => (form = { ...initial });

	$effect(() => {
		void Promise.resolve(data.repo)
			.then((r) => r.defaultBranch)
			.then((b) => {
				if (!dirty) form.branch = b;
			});
	});

	const branches = $derived([
		{ value: form.branch, label: `${form.branch} (default)` },
		{ value: "develop", label: "develop" }
	]);

	const deploys = [
		{ branch: "main", status: "Success", reason: "Config change", when: "5 hours ago" }
	];
</script>

<Pending>
	{#snippet skeleton()}
		<Bones capture={settingsSettingspanelContentSkeletonFixture} />
	{/snippet}
	<!-- an await here suspends the whole navigation, so the awaits live below the boundary -->
	{@const repo = await data.repo}
	{@const subPath = `${domain}/${repo.name}`}
	<div class="flex min-h-9 w-full items-center justify-between gap-4">
		<h1 class="typography-heading-2 text-foreground-default">Sites</h1>
		<SettingsSaveBar {dirty} onreset={reset} />
	</div>

	<div class="flex w-full flex-col gap-4">
		<p class="typography-paragraph-regular text-foreground-muted">
			Serve a static site directly from this repository. Choose a branch and the directory
			containing your <code class="typography-monospace-regular font-mono">index.html</code
			>.<br />
			Only repository owners can configure sites.
		</p>

		{#if deployed}
			<div class="flex gap-2">
				<Tag color="success" icon={Check}>Live at {domain}</Tag>
				<Button icon={ExternalLink}>Open</Button>
			</div>
		{/if}
	</div>

	<SettingsList>
		<SettingsRow
			title="Branch"
			description="The branch to build and deploy the site from."
			stack
		>
			<Select
				rich
				bind:value={form.branch}
				options={branches}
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
					<Radio value="subpath" bind:group={form.type} name="site-type"
						>Sub-path site</Radio
					>
					<CodeChip class="w-fit">{subPath}</CodeChip>
				</div>
			</div>
		</SettingsRow>

		{#if deployed}
			<SettingsRow
				title="Disable site"
				description="Disables the site for this repository. The site will no longer be served."
			>
				<Toggle bind:checked={form.disabled} aria-label="Disable site" />
			</SettingsRow>
		{/if}
	</SettingsList>

	<Separator />

	<SettingsSection title="Recent deploys" headingGap="4" framed={deploys.length > 0}>
		{#if deploys.length === 0}
			<SettingsEmpty message="No deploys yet." />
		{:else}
			{#each deploys as deploy (deploy.branch)}
				<SettingsRow>
					{#snippet label()}
						<span class="flex min-w-0 items-center gap-2">
							<span
								class="typography-monospace-regular font-mono text-foreground-default"
							>
								{deploy.branch}
							</span>
							<Tag color="success" size="small" icon={Check}>{deploy.status}</Tag>
							<Tag color="gray" size="small" icon={Settings2}>{deploy.reason}</Tag>
						</span>
					{/snippet}
					<span class="typography-paragraph-regular text-foreground-subtle"
						>{deploy.when}</span
					>
				</SettingsRow>
			{/each}
		{/if}
	</SettingsSection>
</Pending>
