<script module lang="ts">
	import { defineMeta, type StoryContext } from "@storybook/addon-svelte-csf";
	import { expect } from "storybook/test";
	import RepoListTab from "$lib/components/profile/tabs/RepoListTab.svelte";
	import OrganizationOverviewTab from "$lib/components/profile/organization/OrganizationOverviewTab.svelte";
	import ProfileChrome from "$lib/components/profile/ProfileChrome.svelte";
	import type { ProfileRecord } from "$lib/api/records";
	import type { ProfileCounts, RepoCardData } from "$lib/components/profile/types";

	const identity = { did: "did:plc:dawn", handle: "dawn.tngl.sh" };
	const profile = {
		$type: "sh.tangled.actor.profile",
		description: "building distributed systems, rust backends, and strange social software.",
		pronouns: "she/her",
		location: "the internet",
		links: ["https://tangled.org"],
		bluesky: true
	} as ProfileRecord;
	const counts: ProfileCounts = {
		repos: 30,
		stars: 42,
		strings: 18,
		followers: 523,
		following: 206,
		vouches: 12
	};
	const repos: RepoCardData[] = Array.from({ length: 30 }, (_, index) => ({
		name: `repository-${index}`,
		repoDid: `did:plc:repo${index}`,
		ownerHandle: identity.handle,
		description: "A representative repository description that exercises normal wrapping.",
		createdAt: "2026-08-19T12:00:00Z",
		language: index % 2 === 0 ? "Rust" : "TypeScript",
		stars: 10 + index,
		forks: index % 5
	}));
	const organizationProfile = {
		...profile,
		isOrganization: true,
		pronouns: undefined,
		location: undefined
	} as ProfileRecord;
	type PlayContext = Pick<StoryContext<Record<string, unknown>>, "canvas">;
	const organizationOverview = async ({ canvas }: PlayContext) => {
		await expect(canvas.getByRole("heading", { name: identity.handle })).toBeVisible();
		await expect(canvas.getByRole("link", { name: /Repositories/ })).toBeVisible();
		await expect(canvas.getByRole("link", { name: /Members/ })).toBeVisible();
		await expect(canvas.getByRole("link", { name: "Settings" })).toBeVisible();
		await expect(canvas.getByRole("heading", { name: "Pinned repositories" })).toBeVisible();
	};
	const { Story } = defineMeta({ title: "Profile/ProfileChrome" });
</script>

{#snippet content()}
	<RepoListTab initial={repos} total={repos.length} did={identity.did} handle={identity.handle} />
{/snippet}

{#snippet organizationContent()}
	<OrganizationOverviewTab pinned={repos.slice(0, 4)} handle={identity.handle} />
{/snippet}

<Story name="Skeleton fixture" asChild parameters={{ auth: true }}>
	<ProfileChrome
		{identity}
		{profile}
		loadedCounts={counts}
		viewerVouch={null}
		notJoined={false}
		bobbinUrl="https://bobbin.example.test"
		activeTab=""
		{content}
	/>
</Story>

<Story name="Organization overview" asChild play={organizationOverview} parameters={{ auth: true }}>
	<ProfileChrome
		{identity}
		profile={organizationProfile}
		loadedCounts={counts}
		viewerFollowRkey={null}
		viewerVouch={null}
		notJoined={false}
		bobbinUrl="https://bobbin.example.test"
		activeTab="overview"
		content={organizationContent}
	/>
</Story>
