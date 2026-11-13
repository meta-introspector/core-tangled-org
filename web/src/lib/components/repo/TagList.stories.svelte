<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import TagList from "#lib/components/repo/TagList.svelte";
	import TagCard from "#lib/components/repo/TagCard.svelte";
	import Card from "#lib/components/ui/Card.svelte";
	import type { TagSummary } from "#lib/components/repo/types.ts";

	const tags = [
		{
			name: "v1.0.0",
			commitHash: "0123456789abcdef",
			when: "2026-07-28T09:00:00Z",
			message: "first stable release"
		},
		{
			name: "v0.9.0",
			commitHash: "abcdef0123456789",
			when: "2026-07-20T09:00:00Z"
		}
	];

	const captureTags: TagSummary[] = [
		{
			name: "v1.20.0",
			commitHash: "2096d06d938e680297adeadd71b8320c9f3491d4",
			when: "2026-10-30T12:18:17+02:00",
			taggerName: "lewis",
			message:
				"This release moves repository data into the knot.\n\nRead the upgrade guide for more:\nhttps://tangled.org/docs/upgrading/knots-and-spindles"
		},
		{
			name: "v1.16.1-alpha",
			commitHash: "1d379a324497da39a27e49453c72615607a9b199",
			when: "2026-07-17T11:31:41+01:00",
			taggerName: "Akshay Oppiliappan",
			message:
				"v1.16.1-alpha\n\n* Load spindle engines lazily: if an engine is misconfigured, it\n  prevents the spindle service from exiting early"
		},
		{
			name: "v1.16.0-alpha",
			commitHash: "c5406c96b38abf3be5e4e515124d7492ede2e8ce",
			when: "2026-07-17T09:38:03+01:00",
			taggerName: "Akshay Oppiliappan",
			message:
				"v1.16.0-alpha\n\n* Spindles now support manual triggers\n  * CI on fork based PRs can be manually triggered\n  * Pipelines can be retried\n  * This is a non-backwards compatible change, your knot and spindle\n    will need an upgrade\n* Fix bug with patch application in knots\n* Fix bug with key ingestion in knots"
		},
		{
			name: "v1.15.0-alpha",
			commitHash: "a0d381381751c86d4ed4b8ef46b8b7c6e42d8659",
			when: "2026-06-17T15:31:06+03:00",
			taggerName: "lewis",
			message:
				"v1.15.0-alpha\n\n* knots own their own member & collaborator ACLs, managed over direct XRPC\n* knot secure mode: landlock sandboxing + per-repo UID isolation for git ops\n* one comment lexicon across issues and pull requests, now with reactions\n* focus-mode for issues and pull requests\n* spindle streaming CI logs over SSH with live pipeline status updates\n* new player unlocked: bobbin API"
		},
		{ name: "v1.14.1-alpha", commitHash: "f9c85351f3946f585da9401b29ced88c7726265d" },
		{ name: "v1.14.0-alpha", commitHash: "96a52c9e2fdf6ff2f979afd1c5301cf004da33fb" },
		{
			name: "v1.13.0-alpha",
			commitHash: "c3f60dc17fd6cc709159974f2815a6d14044a106",
			when: "2026-04-02T13:19:58+03:00",
			taggerName: "lewis",
			message:
				"v1.13.0-alpha\n\n* knots assign DIDs to git repositories\n* DID-based repo resolution across knot, appview, and spindle\n* knotmirror: read-only repo mirroring\n* git sites: deploy static sites from repo branches\n* SQLite busy-timeout on all services"
		},
		{
			name: "v1.12.0-alpha",
			commitHash: "8f7e61bf51373c417c6f98339f4c7becb560d299",
			when: "2026-03-02T09:30:08Z",
			taggerName: "Akshay",
			message:
				"v1.12.0-alpha\n\n* fix minor patch application discrepancy between merge-check and merge\n* update blob and tree endpoints to include last-commit info\n* add pagination to tags and branches endpoints\n-----BEGIN SSH SIGNATURE-----\nU1NIU0lHAAAAAQAAADMAAAALc3NoLWVkMjU1MTkAAAAgyPUOf1i4WjYE2v33fKYFrqfPLI\ngoBREioxtS18jz7hcAAAADZ2l0AAAAAAAAAAZzaGE1MTIAAABTAAAAC3NzaC1lZDI1NTE5\nAAAAQIR2kUMXdS3xbwAuPNx8PTcWVfBGUqNHErS5oKhY//OINmKTpVd6JYmNhDUNWJWmfG\norMQIL40Lj2lLHhKD8OAQ=\n-----END SSH SIGNATURE-----"
		},
		{
			name: "v1.11.0-alpha",
			commitHash: "12ef7f8f63ee4a14a552ebed603802c79e4d72f8",
			when: "2025-11-20T08:34:32Z",
			taggerName: "Akshay",
			message:
				"v1.11.0-alpha\n\nBREAKING:\n* rename nix module from tangled-knot to tangled.knot\n\n* add git-submodule support\n* allow customising PLC URL\n* fix issue with tag pushes responding with compare URL\n* fix issue with logs leaking to clients on git push"
		},
		{
			name: "v1.10.0-alpha",
			commitHash: "71d46921a8891ddf80417980d954b145be6cd213",
			when: "2025-10-19T14:14:04+01:00",
			taggerName: "Akshay",
			message:
				"v1.10.0-alpha\n\n* new xrpc endpoint: sh.tangled.repo.deleteBranch\n* knotservers now write change-id headers upon sh.tangled.repo.merge\n* knotservers return compare-branch links upon push\n* performance improvements to reduce zombie git processes"
		},
		{
			name: "v1.9.1-alpha",
			commitHash: "218b13d4e7e7cb4e96a0e8f20f71bb0b93afabf4",
			when: "2025-10-01T00:15:47+01:00",
			taggerName: "Akshay",
			message:
				"v1.9.1-alpha\n\n* new field to sh.tangled.repo.tree: now includes a README candidate\n  that appviews may render alongside the filetree"
		},
		{
			name: "v1.9.0-alpha",
			commitHash: "cb7167b3c02d65367a20504aab6f70fe7dc318ea",
			when: "2025-09-08T15:09:18+01:00",
			taggerName: "Akshay",
			message:
				"v1.9.0-alpha\n\n* replace knot HTTP API with XRPC\n* replace spindle HTTP API with XRPC"
		},
		{
			name: "v1.8.1-alpha",
			commitHash: "784f670e42c3bb278acf0a4b472d3afb81a2248c",
			when: "2025-08-26T11:54:05+01:00",
			taggerName: "Akshay",
			message:
				"v1.8.1-alpha\n\n* fix bug with fresh knotservers where owner was not configured\n  correctly on boot"
		},
		{
			name: "v1.8.0-alpha",
			commitHash: "8dae47cfb25506690fe32082fb973fabdb57af9f",
			when: "2025-08-25T20:31:28+03:00",
			taggerName: "Anirudh Oppiliappan",
			message:
				"v1.8.0-alpha\n\n* `skip-ci` or `ci-skip` push option to skip CI during git push\n* `verbose-ci` or `ci-verbose` push option to report CI errors during push\n* fix for commit counting\n* allow downloading source archive tar balls in tags\n* fixes for spurious jetstream failures\n* fix aggressive blob caching\n* deprecate `KNOT_SERVER_SECRET` and move to `KNOT_SERVER_OWNER`\n* introduce XRPC API for all authenticated endpoints"
		},
		{
			name: "v1.7.0-alpha",
			commitHash: "096eb308fe40e72c29eaa4e597bd3b716951708c",
			when: "2025-07-22T18:29:30+01:00",
			taggerName: "Akshay",
			message:
				"v1.7.0-alpha\n\nknotserver:\n* rework Branches and Tags endpoint to use `git for-each-ref`. this is\n  far more performant that go-git's reference iterator, and it is not\n  susceptible to the infamous map-write-while-read bug on larger repos.\n* emit language breakdown information in gitRefUpdate, this allows\n  appviews to update their knowledge of a repo language more often.\n* improved error handling in knotserver/internal. it should now be\n  easier to debug failed hooks or pipeline events."
		},
		{
			name: "v1.6.0-alpha",
			commitHash: "80dba691739b90e5fafc511b3008f86acffb025a",
			when: "2025-07-11T18:06:21+03:00",
			taggerName: "Anirudh Oppiliappan",
			message:
				"v1.6.0-alpha\n\nknotserver:\n* new /events wss endpoint that pushes git & pipeline events\n* a host of CI related changes\n\nspindle:\n* the new CI runner"
		},
		{
			name: "v1.5.0-alpha",
			commitHash: "eca60837c363e7ff047615bca4b141777eab6486",
			when: "2025-06-19T11:59:06+01:00",
			taggerName: "Akshay",
			message:
				"v1.5.0-alpha\n\n* emit event streams from knots: the post-receive hook now emits events\n  with ref-update metadata\n* cache merge checks\n* improve format-patch calculation logic to work on criss-crossing git\n  trees\n* setup git hooks on repo creation"
		},
		{
			name: "v1.4.0-alpha",
			commitHash: "17a86e6a5c1a722d2e951debf9fddb6911145110",
			when: "2025-05-30T13:21:28+03:00",
			taggerName: "Anirudh Oppiliappan",
			message:
				'v1.4.0-alpha\n\n* support for git protocol v2 by @tjh.dev\n* knotserver performance improvements for commit listing & last commit\n  times\n* unified knot cli: a single "knot" command for the server, guard, keys\n  and more in the future'
		},
		{
			name: "v1.3.0-alpha",
			commitHash: "3953ee26ba56c56a695d8619656919b5255e8275",
			when: "2025-05-20T18:07:34+03:00",
			taggerName: "Anirudh Oppiliappan",
			message:
				"v1.3.0-alpha\n\n* knotserver: add change-id[0] support\n\n[0]: https://jj-vcs.github.io/jj/latest/glossary/#change-id"
		},
		{
			name: "v1.2.2-alpha",
			commitHash: "d6ec5bd432bccbd426362dbad4d1ec44c903d863",
			when: "2025-05-20T14:27:08+03:00",
			taggerName: "Anirudh Oppiliappan",
			message:
				"v1.2.2-alpha\n\n* introduce syncing branches from origin in forks\n* better support for empty repos (shows other non-default have been\n  updated)\n* show more info when we reject a http push"
		},
		{
			name: "v1.2.1-alpha",
			commitHash: "730a60de2859f2c73a0197c7b4751ac7597fd4a7",
			when: "2025-05-05T21:39:51+03:00",
			taggerName: "Anirudh Oppiliappan",
			message: "v1.2.1-alpha\n\n* knotserver: fix serving raw svgs"
		},
		{
			name: "v1.2.0-alpha",
			commitHash: "7edbc4468630c405fcf6c8a865c32dac5adb5146",
			when: "2025-05-03T16:42:51+03:00",
			taggerName: "Anirudh Oppiliappan",
			message:
				"v1.2.0-alpha\n\n* can now upload release artifacts, stored as a blob in the pds\n* improved repo index with tags and branch listing\n* relative links to files and folders in the repo\n* image links are now fronted by a camo proxy service which also caches to cloudflare"
		},
		{
			name: "v1.1.2-alpha",
			commitHash: "f13bcce73a1d688d15bed1e2e458cc21be7f4d4b",
			when: "2025-04-30T18:29:57+03:00",
			taggerName: "Anirudh Oppiliappan",
			message:
				"v1.1.2-alpha\n\n* lexicon updates to sh.tangled.knot.member\n* fixes for NewHiddenRef (and other functions) to url.PathUnescape refs\n* updates for /tags and /branches endpoints to serve more data"
		},
		{
			name: "v1.1.1-alpha",
			commitHash: "e68aa07ca564e4be24049f24eeec797e1ee29658",
			when: "2025-04-22T01:13:46+03:00",
			taggerName: "Anirudh Oppiliappan",
			message: "knotserver: add missing format_patch capability"
		},
		{
			name: "v1.1.0-alpha",
			commitHash: "fac0abc12c38f08e4b6563952c7a864d9239102a",
			when: "2025-04-21T10:25:24+03:00",
			taggerName: "Anirudh Oppiliappan",
			message:
				"v1.1.0-alpha\n\nknotserver: now uses format-patch for branch/fork pulls\nappview: several changes to support format-patch, both in the UI and\nunder the hood"
		},
		{ name: "v1.0.6-alpha", commitHash: "c46e25ce681f53007d31d7b9273f0315f81d76a6" },
		{ name: "v1.0.5-alpha", commitHash: "9cb8591eaf8fe5f86fbb5b0763b8e012411d2ed0" },
		{ name: "v1.0.4-alpha", commitHash: "e37f688dd70e624ae81aa9a943f33da2701a2452" },
		{ name: "v1.0.3-alpha", commitHash: "5fc76ee3a9383bdf00cbf664d9e33af2278fda55" },
		{ name: "v1.0.2-alpha", commitHash: "ea11ecd77a1acab4fdd60b78614d16c11ec3a4cf" },
		{ name: "v1.0.1-alpha", commitHash: "efad8fdb67f55ff084095be8690350b7a7801aca" },
		{ name: "v1.0.0-alpha", commitHash: "b322b595e7313382c6a61a84a9373a5442390ff9" }
	];

	const { Story } = defineMeta({
		title: "Repo/TagList",
		component: TagList,
		tags: ["autodocs"],
		args: { ownerHandle: "alice", repoName: "tangled", tags }
	});
</script>

<Story name="Latest tag and release history" />
<Story name="Tag without timestamp" args={{ tags: [tags[1]] }} />
<Story name="No tags" args={{ tags: [] }} />
<Story name="Skeleton fixture" asChild>
	<Card padding="none" class="flex flex-col">
		{#each captureTags as tag (tag.name)}
			<TagCard ownerHandle="tangled.org" repoName="core" {tag} />
		{/each}
	</Card>
</Story>
