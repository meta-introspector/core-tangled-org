<script lang="ts">
	import { resolve } from "$app/paths";
	import Branch from "$icon/branch";
	import Commit from "$icon/commit";
	import MagnifyingGlassCode from "$icon/magnifying-glass-code";
	import Tags from "$icon/tags";
	import Input from "#lib/components/ui/Input.svelte";
	import CloneDropdown from "#lib/components/repo/CloneDropdown.svelte";
	import PanelHeader from "#lib/components/repo/PanelHeader.svelte";
	import RefSelector from "#lib/components/repo/RefSelector.svelte";
	import type { GitRepoInfo } from "#lib/components/repo/types.ts";

	interface Props {
		repo: GitRepoInfo;
		ref: string;
		refs: { branches?: string[]; tags?: string[] };
		totalCommits?: number;
		totalBranches?: number;
		totalTags?: number;
		bobbinUrl: string;
	}

	let { repo, ref, refs, totalCommits, totalBranches, totalTags, bobbinUrl }: Props = $props();

	const base = $derived(`/${repo.ownerHandle}/${repo.name}`);
	const encodedRef = $derived(encodeURIComponent(ref));
</script>

<div class="flex flex-wrap items-center justify-between gap-sm">
	<RefSelector
		ownerHandle={repo.ownerHandle}
		repoName={repo.name}
		current={ref}
		branches={refs.branches}
		tags={refs.tags}
		defaultBranch={repo.git.defaultBranch}
		search={repo.private === false}
	/>

	{#if repo.private === false}
		<form
			class="hidden md:block md:w-64"
			method="GET"
			action={resolve(`${base}/search` as "/")}
		>
			<Input
				class="w-full"
				type="text"
				name="q"
				placeholder="Find files or code..."
				aria-label="Search this repository"
				iconLeft={MagnifyingGlassCode}
			/>
		</form>
	{/if}

	<div class="flex w-full items-center justify-between gap-sm md:w-auto">
		<div class="flex items-center gap-xl pl-2xs md:hidden">
			<PanelHeader
				compact
				title="Commits"
				icon={Commit}
				href={`${base}/commits/${encodedRef}`}
				count={totalCommits}
			/>
			<PanelHeader
				compact
				title="Branches"
				icon={Branch}
				href={`${base}/branches`}
				count={totalBranches}
			/>
			<PanelHeader compact title="Tags" icon={Tags} href={`${base}/tags`} count={totalTags} />
		</div>
		<CloneDropdown {repo} {ref} {bobbinUrl} />
	</div>
</div>
