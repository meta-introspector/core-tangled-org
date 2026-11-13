<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import FileTree from "#lib/components/repo/FileTree.svelte";
	import LastCommitPanel from "#lib/components/repo/LastCommitPanel.svelte";
	import TreeHeader from "#lib/components/repo/TreeHeader.svelte";
	import Card from "#lib/components/ui/Card.svelte";
	import type { TreeEntrySummary } from "#lib/components/repo/types.ts";

	const entries: TreeEntrySummary[] = [
		{
			name: "containerfiles",
			kind: "directory",
			size: 0,
			lastCommitHash: "3406479f009c5963088664e0e99b3c1f4d720ae5",
			lastCommitWhen: "2026-10-26T17:36:39+09:00",
			lastCommitMessage:
				"Cargo,nix,knotmirror/crates: rename `gitmirror*` crates to `knotmirror*`"
		},
		{
			name: "crates",
			kind: "directory",
			size: 0,
			lastCommitHash: "a79fd7d5816716090d1206187b71987d6c1eddc2",
			lastCommitWhen: "2026-11-12T20:46:40+03:00",
			lastCommitMessage: "bobbin/xrpc: let a test helper go unused in some test binaries"
		},
		{
			name: "worker",
			kind: "directory",
			size: 0,
			lastCommitHash: "ab09a8ee1d9278bb71ddeff249388130d3464e16",
			lastCommitWhen: "2026-10-01T15:55:53+09:00",
			lastCommitMessage: "bobbin: rename `mirror_v2` to `mirror`"
		},
		{
			name: "default.nix",
			kind: "file",
			size: 550,
			lastCommitHash: "2a93a241674a777cb8d898317ab805339580c1cb",
			lastCommitWhen: "2026-05-28T10:02:02+03:00",
			lastCommitMessage: "rustfmt: don't try to format autogened _lex"
		},
		{
			name: "example.toml",
			kind: "file",
			size: 12545,
			lastCommitHash: "b9b215be0347294c501fa721600b004237fae070",
			lastCommitWhen: "2026-11-11T17:20:37+02:00",
			lastCommitMessage:
				"bobbin: sync future private git repos as an indexer, poll-only for now"
		}
	];
	const commit = {
		hash: "a79fd7d5816716090d1206187b71987d6c1eddc2",
		shortHash: "a79fd7d5",
		subject: "bobbin/xrpc: let a test helper go unused in some test binaries",
		body: "",
		authorName: "dawn",
		authorEmail: "dawn@tangled.org",
		when: "2026-11-12T20:46:40+03:00"
	};
	const { Story } = defineMeta({ title: "Bones/TreeView" });
</script>

<Story name="Skeleton fixture" asChild>
	<Card padding="none" class="relative mx-auto w-full p-md">
		<TreeHeader
			ownerHandle="tangled.org"
			repoName="core"
			ref="master"
			path="bobbin"
			{entries}
		/>
		<LastCommitPanel ownerHandle="tangled.org" repoName="core" {commit} />
		<FileTree
			ownerHandle="tangled.org"
			repoName="core"
			ref="master"
			{entries}
			path="bobbin"
			withMessage
		/>
	</Card>
</Story>
