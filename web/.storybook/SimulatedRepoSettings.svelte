<script lang="ts">
	import SettingsPanel from "#lib/components/settings/SettingsPanel.svelte";
	import SettingsHeader from "#lib/components/settings/SettingsHeader.svelte";
	import SettingsBlock from "#lib/components/settings/SettingsBlock.svelte";
	import SettingsList from "#lib/components/settings/SettingsList.svelte";
	import SettingsRow from "#lib/components/settings/SettingsRow.svelte";
	import Pending from "#lib/components/ui/Pending.svelte";
	import Bones from "#lib/components/ui/Bones.svelte";
	import settingsSettingspanelContentSkeletonFixture from "#lib/bones/settings-settingspanel--content-skeleton-fixture.bones.json";
	import { settle, stream, endNavigation } from "#lib/api/load.ts";
	import SlidersHorizontal from "$icon/sliders-horizontal";
	import UsersRound from "$icon/users-round";
	import Layers from "$icon/layers";

	let activeTab = $state("general");
	let loadDelay = $state(600); // ms
	let statusLog = $state<string[]>([]);

	type Collaborator = { did: string; handle: string; role: string };
	type TabData = {
		labels?: string[] | Promise<string[]>;
		collaborators?: Collaborator[] | Promise<Collaborator[]>;
		spindles?: string[] | Promise<string[]>;
	};

	let pageData = $state<TabData>({
		labels: ["bug", "enhancement"]
	});

	const items = [
		{ id: "general", label: "General", href: "#general", icon: SlidersHorizontal },
		{ id: "access", label: "Access", href: "#access", icon: UsersRound },
		{ id: "pipelines", label: "Pipelines", href: "#pipelines", icon: Layers }
	];

	function log(msg: string) {
		statusLog = [...statusLog.slice(-5), `${performance.now().toFixed(0)}ms: ${msg}`];
	}

	async function navigateTab(id: string) {
		log(`Navigating to ${id}`);
		const start = performance.now();

		let rawData: TabData = {};
		if (id === "general") {
			const p = new Promise<string[]>((res) =>
				setTimeout(() => res(["bug", "enhancement", "feature"]), loadDelay)
			);
			rawData = { labels: stream(p) };
		} else if (id === "access") {
			const p = new Promise<Collaborator[]>((res) =>
				setTimeout(
					() =>
						res([
							{ did: "did:plc:1", handle: "alice.tngl.sh", role: "Owner" },
							{ did: "did:plc:2", handle: "bob.tngl.sh", role: "Collaborator" }
						]),
					loadDelay
				)
			);
			rawData = { collaborators: stream(p) };
		} else if (id === "pipelines") {
			const p = new Promise<string[]>((res) =>
				setTimeout(() => res(["spindle.tangled.sh"]), loadDelay)
			);
			rawData = { spindles: stream(p) };
		}

		const settled = await settle(rawData);
		log(
			`settle() finished after ${(performance.now() - start).toFixed(0)}ms. Swapping component.`
		);

		activeTab = id;
		pageData = settled;
		endNavigation();
	}
</script>

<div class="flex w-full flex-col gap-md p-md">
	<div
		class="flex items-center gap-md rounded-sm border border-border-default bg-background-subtle p-sm"
	>
		<span class="text-sm font-medium">Request Delay:</span>
		<button
			id="delay-100"
			class="rounded-sm border px-xs py-2xs text-xs {loadDelay === 100
				? 'bg-black text-white'
				: 'bg-white'}"
			onclick={() => (loadDelay = 100)}
		>
			100ms (&lt; 200ms)
		</button>
		<button
			id="delay-600"
			class="rounded-sm border px-xs py-2xs text-xs {loadDelay === 600
				? 'bg-black text-white'
				: 'bg-white'}"
			onclick={() => (loadDelay = 600)}
		>
			600ms (&gt; 200ms)
		</button>
	</div>

	<!-- Log display -->
	<div
		id="status-log"
		class="h-20 overflow-auto rounded-sm bg-black p-xs font-mono text-xs text-green-400"
	>
		{#each statusLog as entry, i (i)}
			<div>{entry}</div>
		{/each}
	</div>

	<!-- Custom nav buttons -->
	<div class="flex gap-xs">
		{#each items as item (item.id)}
			<button
				id="btn-nav-{item.id}"
				class="rounded-sm border px-sm py-1.5 text-sm font-medium {activeTab === item.id
					? 'bg-black text-white'
					: 'bg-background-default'}"
				onclick={() => navigateTab(item.id)}
			>
				{item.label}
			</button>
		{/each}
	</div>

	<!-- SettingsPanel layout with {#key activeTab} and each tab having Pending -->
	<SettingsPanel {items} active={activeTab} label="Repository settings">
		{#key activeTab}
			{#if activeTab === "general"}
				<Pending>
					{#snippet skeleton()}
						<div id="general-skeleton" class="border border-blue-500 p-xs">
							<span class="text-xs font-bold text-blue-500">[GENERAL SKELETON]</span>
							<Bones capture={settingsSettingspanelContentSkeletonFixture} />
						</div>
					{/snippet}
					{@const labels = await pageData.labels}
					<div id="general-content">
						<SettingsHeader
							title="General"
							description="Configure repository behavior and defaults."
						/>
						<SettingsBlock title="Labels" description="Issue and PR labels">
							<SettingsList>
								{#each labels as label (label)}
									<SettingsRow title={label} />
								{/each}
							</SettingsList>
						</SettingsBlock>
					</div>
				</Pending>
			{:else if activeTab === "access"}
				<Pending>
					{#snippet skeleton()}
						<div id="access-skeleton" class="border border-green-500 p-xs">
							<span class="text-xs font-bold text-green-500">[ACCESS SKELETON]</span>
							<Bones capture={settingsSettingspanelContentSkeletonFixture} />
						</div>
					{/snippet}
					{@const collaborators = await pageData.collaborators}
					<div id="access-content">
						<SettingsHeader title="Access" />
						<SettingsBlock
							title="Collaborators"
							description="Manage repository collaborators"
						>
							<SettingsList>
								{#each collaborators as c (c.did)}
									<SettingsRow title={c.handle}>
										{#snippet label()}
											<span>{c.handle} ({c.role})</span>
										{/snippet}
									</SettingsRow>
								{/each}
							</SettingsList>
						</SettingsBlock>
					</div>
				</Pending>
			{:else if activeTab === "pipelines"}
				<Pending>
					{#snippet skeleton()}
						<div id="pipelines-skeleton" class="border border-purple-500 p-xs">
							<span class="text-xs font-bold text-purple-500"
								>[PIPELINES SKELETON]</span
							>
							<Bones capture={settingsSettingspanelContentSkeletonFixture} />
						</div>
					{/snippet}
					{@const spindles = await pageData.spindles}
					<div id="pipelines-content">
						<SettingsHeader title="Pipelines" />
						<SettingsBlock title="Spindles" description="Configured spindles">
							<SettingsList>
								{#each spindles as s (s)}
									<SettingsRow title={s} />
								{/each}
							</SettingsList>
						</SettingsBlock>
					</div>
				</Pending>
			{/if}
		{/key}
	</SettingsPanel>
</div>
