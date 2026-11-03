<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import GitBranch from "$icon/git-branch";
	import Tags from "$icon/tags";
	import BranchList from "#lib/components/repo/BranchList.svelte";
	import RepoSection from "#lib/components/repo/RepoSection.svelte";
	import TagList from "#lib/components/repo/TagList.svelte";
	import type { BranchSummary, TagSummary } from "#lib/components/repo/types.ts";
	import type { ArtifactSummary } from "#lib/api/artifact.ts";

	type Fixture = "demo" | "worst" | "empty" | "one" | "huge";
	const FIXTURES: Fixture[] = ["demo", "worst", "empty", "one", "huge"];
	const LABELS: Record<Fixture, string> = {
		demo: "Demo data",
		worst: "Worst case",
		empty: "Empty",
		one: "One",
		huge: "1,000 rows"
	};
	const WIDTHS = [300, 400, 320, 1024];

	const hash = (seed: number) => seed.toString(16).padStart(40, "0");

	const artifact = (name: string, size: number, seed: number): ArtifactSummary => ({
		uri: `at://did:plc:repo/org.tangled.repo.artifact/3m${seed}aaaaaaaa`,
		oid: hash(seed),
		name,
		blobCid: `bafkrei${seed}`,
		size,
		createdAt: "2026-11-01T12:00:00Z"
	});

	const demoBranches: BranchSummary[] = [
		{ name: "main", hash: hash(1), when: "2026-11-02T09:00:00Z", isDefault: true },
		{ name: "feature/storybook", hash: hash(2), when: "2026-11-01T09:00:00Z", isDefault: false }
	];

	const worstBranches: BranchSummary[] = [
		{
			name: "release/2026.11-lts-backport-of-security-fixes-for-knot-and-spindle",
			hash: hash(3),
			when: "2026-11-03T09:59:00Z",
			isDefault: true
		},
		{
			name: "dependabot/npm_and_yarn/web/storybook/addon-svelte-csf-5.0.10-and-vitest-browser-playwright-5.0.4",
			hash: hash(4),
			when: "2023-01-14T09:00:00Z",
			isDefault: false
		},
		{ name: "x", hash: hash(5), isDefault: false },
		{
			name: "feature/日本語ローカライズとアクセシビリティ改善",
			hash: hash(6),
			when: "2026-10-30T09:00:00Z",
			isDefault: false
		},
		{
			name: "aleksandra/wiśniewska-kowalczyk-fix-ünïcödé-handles",
			hash: hash(7),
			when: "2026-11-03T10:00:00Z",
			isDefault: false
		}
	];

	const demoTags: TagSummary[] = [
		{ name: "v1.0.0", commitHash: hash(10), when: "2026-11-01T09:00:00Z" },
		{ name: "v0.9.0", commitHash: hash(11), when: "2026-10-20T09:00:00Z" }
	];

	const demoTagsWithArtifacts: TagSummary[] = [
		{
			...demoTags[0],
			artifacts: [
				artifact("tangled-v1.0.0-linux-amd64.tar.gz", 12_400_000, 1),
				artifact("tangled-v1.0.0-darwin-arm64.tar.gz", 11_900_000, 2)
			]
		},
		demoTags[1]
	];

	const worstTagName = "v1.0.0-rc.1+build.20261103.sha.9f8e7d6c5b4a3f2e1d0c9b8a7f6e5d4c3b2a1f0e";
	const worstTags: TagSummary[] = [
		{
			name: worstTagName,
			commitHash: hash(12),
			when: "2026-11-03T10:00:00Z",
			artifacts: [
				artifact(
					"tangled-knot-v1.0.0-rc.1-x86_64-unknown-linux-musl-static-with-debug-symbols.tar.gz",
					52_428_800,
					3
				),
				artifact("SHA256SUMS", 0, 4),
				artifact("a", 1, 5),
				artifact("checksums.txt.sig", 566, 6),
				artifact("tangled_1.0.0~rc1-1_arm64.deb", 9_437_184, 7),
				artifact("Tangled Setup 1.0.0-rc.1 (Universal).dmg", 48_234_496, 8),
				artifact("sbom.spdx.json", 1_284_000, 9)
			]
		},
		{ name: "v0.9.0", commitHash: hash(13), when: "2026-10-20T09:00:00Z" }
	];

	const worstTagsNoArtifacts: TagSummary[] = [
		{ name: worstTagName, commitHash: hash(14), when: "2026-11-03T10:00:00Z" },
		{ name: "v0", commitHash: hash(15) },
		{ name: "nightly-2026-11-03-日本語", commitHash: hash(16), when: "2019-03-01T09:00:00Z" },
		{ name: "v0.9.0", commitHash: hash(17), when: "2026-10-20T09:00:00Z", artifacts: [] }
	];

	const huge = <T,>(make: (index: number) => T) =>
		Array.from({ length: 1000 }, (_, i) => make(i));

	const fixtures: Record<
		Fixture,
		{ branches: BranchSummary[]; tags: TagSummary[]; tagsAlt: TagSummary[]; currentRef: string }
	> = {
		demo: {
			branches: demoBranches,
			tags: demoTagsWithArtifacts,
			tagsAlt: demoTags,
			currentRef: "main"
		},
		worst: {
			branches: worstBranches,
			tags: worstTags,
			tagsAlt: worstTagsNoArtifacts,
			currentRef: worstBranches[0].name
		},
		empty: { branches: [], tags: [], tagsAlt: [], currentRef: "main" },
		one: {
			branches: [demoBranches[0]],
			tags: [
				{
					...demoTags[0],
					artifacts: [
						...worstTags[0].artifacts!.slice(0, 3),
						artifact("one-more.zip", 2048, 20)
					]
				}
			],
			tagsAlt: [demoTags[0]],
			currentRef: "main"
		},
		huge: {
			branches: huge((i) => ({
				name: `feature/branch-${i}`,
				hash: hash(1000 + i),
				when: "2026-11-01T09:00:00Z",
				isDefault: i === 0
			})),
			tags: [
				{
					...demoTags[0],
					artifacts: huge((i) => artifact(`artifact-${i}.tar.gz`, i * 1_000, 2000 + i))
				}
			],
			tagsAlt: huge((i) => ({ name: `v0.${i}.0`, commitHash: hash(3000 + i) })),
			currentRef: "feature/branch-500"
		}
	};

	const { Story } = defineMeta({
		title: "Repo/RefLists stress",
		tags: ["!autodocs"],
		parameters: { layout: "fullscreen" }
	});
</script>

<script lang="ts">
	const initial = (): Fixture => {
		const value = new URLSearchParams(window.location.search).get("data");
		return FIXTURES.includes(value as Fixture) ? (value as Fixture) : "demo";
	};
	let fixture = $state<Fixture>(initial());
	let width = $state(WIDTHS[0]);

	const pick = (next: Fixture) => {
		fixture = next;
		const url = new URL(window.location.href);
		url.searchParams.set("data", next);
		window.history.replaceState(null, "", url);
	};
</script>

<Story name="Worst case toggle" asChild>
	{@const data = fixtures[fixture]}
	<div class="flex flex-wrap items-start gap-md p-md pb-24" data-testid="stress">
		{#each [data.tags, data.tagsAlt] as tags, column (column)}
			<div class="flex flex-col border border-border-default" style:width={`${width}px`}>
				<RepoSection
					title="Branches"
					icon={GitBranch}
					href="/alice/tangled/branches"
					bodyClass="-mx-1.5"
					count={data.branches.length}
				>
					<BranchList
						ownerHandle="alice"
						repoName="tangled"
						branches={[
							...data.branches.filter((branch) => branch.name === data.currentRef),
							...data.branches.filter((branch) => branch.name !== data.currentRef)
						].slice(0, 3)}
						currentRef={data.currentRef}
					/>
				</RepoSection>
				<RepoSection
					title="Tags"
					icon={Tags}
					href="/alice/tangled/tags"
					bodyClass="-mx-1.5"
					count={tags.length}
				>
					<TagList
						ownerHandle="alice"
						repoName="tangled"
						tags={column === 0 ? tags : tags.slice(0, 5)}
					/>
				</RepoSection>
			</div>
		{/each}
	</div>
	<div
		style="position:fixed;bottom:16px;left:50%;transform:translateX(-50%);display:flex;gap:8px;font:12px system-ui;background:#e5e5e5;padding:4px;border-radius:999px;color:#111"
	>
		{#each FIXTURES as option (option)}
			<button
				type="button"
				data-fixture={option}
				style={`border:0;border-radius:999px;padding:4px 10px;cursor:pointer;background:${fixture === option ? "#fff" : "transparent"}`}
				onclick={() => pick(option)}>{LABELS[option]}</button
			>
		{/each}
		<select
			bind:value={width}
			aria-label="Width"
			style="border:0;border-radius:999px;padding:2px 6px"
		>
			{#each WIDTHS as option (option)}
				<option value={option}>{option}px</option>
			{/each}
		</select>
	</div>
</Story>
