<script lang="ts">
	import type { ComponentProps, Snippet } from "svelte";
	import RepoChrome from "#lib/components/repo/RepoChrome.svelte";
	import Bones from "#lib/components/ui/Bones.svelte";
	import repoRepoheaderFullMetadata from "#lib/bones/repo-repoheader--full-metadata.bones.json";
	import repoRepochromeSkeletonFixture from "#lib/bones/repo-repochrome--skeleton-fixture.bones.json";
	import Pending from "#lib/components/ui/Pending.svelte";

	type Props = Omit<ComponentProps<typeof RepoChrome>, "showTabs"> & {
		children: Snippet;
		repoKey?: string;
		standalone?: boolean;
		bare?: boolean;
		fullWidth?: boolean;
		fillViewport?: boolean;
	};

	let {
		children,
		repoKey,
		standalone = false,
		bare = false,
		fullWidth = false,
		fillViewport = false,
		...chrome
	}: Props = $props();
</script>

<section
	class={standalone
		? "contents"
		: fullWidth
			? `w-full pt-xs ${bare ? "sm:pl-xs" : "flex min-h-0 grow flex-col pb-xs sm:px-xs"}`
			: "mx-auto w-full max-w-page py-xl"}
	data-flush-bottom={fullWidth && !bare ? "" : undefined}
	data-fill-viewport={fillViewport ? "" : undefined}
>
	<!-- remount on navigation, svelte only paints a pending snippet when the boundary is new -->
	{#key repoKey}
		{#if !standalone}
			<Pending>
				{#snippet skeleton()}
					{#if bare}
						<Bones capture={repoRepoheaderFullMetadata} />
					{:else}
						<Bones class="-mb-px" capture={repoRepochromeSkeletonFixture} />
					{/if}
				{/snippet}
				<!-- header collapses on error, the boundary below shows the full failure -->
				{#snippet failed(_error: unknown)}
					<span class="hidden"></span>
				{/snippet}
				<RepoChrome {...chrome} showTabs={!bare} />
			</Pending>
		{/if}
		{@render children()}
	{/key}
</section>
