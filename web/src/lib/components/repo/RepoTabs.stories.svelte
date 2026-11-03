<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import RepoTabs from "#lib/components/repo/RepoTabs.svelte";
	import { accessFor, NO_ACCESS } from "#lib/api/access.ts";
	import type { RepoInfo } from "#lib/components/repo/types.ts";

	const repo: RepoInfo = {
		uri: "at://did:plc:repo/sh.tangled.repo.repo/3jzrepo",
		rkey: "3jzrepo",
		name: "tangled",
		ownerDid: "did:plc:owner",
		ownerHandle: "alice.test",
		knot: "knot1.tangled.sh",
		git: { defaultBranch: "main", isEmpty: false }
	};

	const { Story } = defineMeta({
		title: "Repo/RepoTabs",
		component: RepoTabs,
		tags: ["autodocs"],
		args: {
			repo,
			counts: { stars: 128, issues: 7, pulls: 3, forks: 12 },
			access: NO_ACCESS,
			active: "overview"
		}
	});
</script>

<Story name="Overview" />
<Story name="Issues" args={{ active: "issues" }} />
<Story name="Pulls" args={{ active: "pulls" }} />
<Story name="Pipelines" args={{ active: "pipelines" }} />
<Story name="Settings" args={{ access: accessFor("owner"), active: "settings" }} />
