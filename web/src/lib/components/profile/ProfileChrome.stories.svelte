<script module lang="ts">
	import { defineMeta, type StoryContext } from "@storybook/addon-svelte-csf";
	import { expect } from "storybook/test";
	import type { CanonicalResourceUri } from "@atcute/lexicons/syntax";
	import OrganizationOverviewTab from "#lib/components/profile/organization/OrganizationOverviewTab.svelte";
	import { clear as clearCache } from "#lib/api/cache.ts";
	import ProfileChrome from "#lib/components/profile/ProfileChrome.svelte";
	import OverviewTab from "#lib/components/profile/tabs/OverviewTab.svelte";
	import type { ProfileRecord } from "#lib/api/records.ts";
	import type {
		ProfileActivityData,
		ProfileCounts,
		RepoCardData
	} from "#lib/components/profile/types.ts";

	const identity = { did: "did:plc:david" as const, handle: "david.tngl.sh" };
	const profileUri: CanonicalResourceUri = "at://did:plc:david/org.tangled.actor.profile/self";
	const profile = {
		$type: "org.tangled.actor.profile",
		description: "building distributed systems, rust backends, and strange social software.",
		pronouns: "she/her",
		location: "the internet",
		links: ["https://tangled.org"]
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
	const activityShape = [
		{ commits: 268, repos: 1, issues: 3, pulls: 6 },
		{ commits: 431, repos: 0, issues: 5, pulls: 12 },
		{ commits: 152, repos: 2, issues: 1, pulls: 4 },
		{ commits: 604, repos: 0, issues: 7, pulls: 15 },
		{ commits: 312, repos: 1, issues: 2, pulls: 8 },
		{ commits: 1300, repos: 3, issues: 4, pulls: 10 }
	];
	const activity: ProfileActivityData = {
		months: activityShape.map((month, index) => {
			const monthsAgo = 5 - index;
			return {
				monthsAgo,
				commits: month.commits,
				repos: Array.from({ length: month.repos }, (_, repo) => ({
					repoDid: `did:plc:repo-${monthsAgo}-${repo}`,
					ownerHandle: identity.handle,
					name: `${["knot", "spindle", "bobbin"][repo % 3]}-${monthsAgo}${repo}`,
					forked: repo % 3 === 2
				})),
				issues: Array.from({ length: month.issues }, (_, issue) => ({
					uri: `at://${identity.did}/sh.tangled.repo.issue/3mi${monthsAgo}${issue}`,
					rkey: `3mi${monthsAgo}${issue}`,
					title: "Knot mirror drops refs after a force push",
					state: issue % 3 === 0 ? ("closed" as const) : ("open" as const),
					repo: { repoDid: "did:plc:core", ownerHandle: "tangled.org", name: "core" }
				})),
				pulls: Array.from({ length: month.pulls }, (_, pull) => ({
					uri: `at://${identity.did}/sh.tangled.repo.pull/3mp${monthsAgo}${pull}`,
					rkey: `3mp${monthsAgo}${pull}`,
					title: "Derive activity geometry from the measured width",
					state: pull % 4 === 3 ? ("open" as const) : ("merged" as const),
					repo: { repoDid: "did:plc:core", ownerHandle: "tangled.org", name: "core" }
				}))
			};
		}),
		truncated: true
	};
	type PlayContext = Pick<StoryContext<Record<string, unknown>>, "canvas">;
	const userOverview = async ({ canvas }: PlayContext) => {
		await expect(
			canvas.getByRole("heading", { name: `${identity.handle} ${profile.pronouns}` })
		).toBeVisible();
		await expect(canvas.getByRole("heading", { name: "Activity" })).toBeVisible();
		await expect(canvas.getByText("1.3k")).toHaveTextContent("1.3k commits");
		await expect(canvas.getByRole("heading", { name: "Pinned repositories" })).toBeVisible();
	};
	const organizationOverview = async ({ canvas }: PlayContext) => {
		await expect(canvas.getByRole("heading", { name: identity.handle })).toBeVisible();
		await expect(canvas.getByRole("link", { name: /Repositories/ })).toBeVisible();
		await expect(canvas.queryByRole("link", { name: /Members/ })).not.toBeInTheDocument();
		await expect(canvas.getByRole("heading", { name: "Pinned repositories" })).toBeVisible();
	};
	const organizationAsVisitor = async (context: PlayContext) => {
		await organizationOverview(context);
		await expect(
			context.canvas.queryByRole("link", { name: "Settings" })
		).not.toBeInTheDocument();
		await expect(context.canvas.queryByText("Managed by")).not.toBeInTheDocument();
	};
	const organizationAsController = async (context: PlayContext) => {
		await organizationOverview(context);
		const settings = await context.canvas.findByRole("link", { name: "Settings" });
		await expect(settings).toHaveAttribute("href", `/${identity.handle}?tab=settings`);
	};

	const tranquilDid = "did:web:tranquil.example";
	const mintServiceAuth = (pathname: string) =>
		pathname.startsWith("/xrpc/com.atproto.server.getServiceAuth")
			? Response.json({ token: "service-jwt" })
			: Response.json({ error: "NotFound" }, { status: 404 });
	const installFetchMock = () => {
		clearCache();
		const original = window.fetch;
		window.fetch = async (input, init) => {
			const url = String(input instanceof Request ? input.url : input);
			if (url === "https://tranquil.example/xrpc/_delegation.listControlledAccounts")
				return Response.json({
					accounts: [
						{
							did: identity.did,
							handle: identity.handle,
							grantedScopes: "atproto account:*?action=manage",
							grantedAt: "2026-01-01T00:00:00.000Z"
						}
					]
				});
			return original(input, init);
		};
		return () => {
			window.fetch = original;
		};
	};

	const { Story } = defineMeta({ title: "Profile/ProfileChrome", beforeEach: installFetchMock });
</script>

{#snippet content()}
	<OverviewTab pinned={repos.slice(0, 4)} {activity} handle={identity.handle} />
{/snippet}

{#snippet organizationContent()}
	<OrganizationOverviewTab pinned={repos.slice(0, 4)} handle={identity.handle} />
{/snippet}

<Story name="User overview" asChild play={userOverview} parameters={{ auth: true }}>
	<ProfileChrome
		{identity}
		{profile}
		loadedCounts={counts}
		notJoined={false}
		bobbinUrl="https://bobbin.example.test"
		activeTab="overview"
		{content}
	/>
</Story>

<Story
	name="Organization overview"
	asChild
	play={organizationAsVisitor}
	parameters={{ auth: true }}
>
	<ProfileChrome
		{identity}
		profile={organizationProfile}
		loadedCounts={counts}
		viewerFollowRkey={null}
		notJoined={false}
		bobbinUrl="https://bobbin.example.test"
		delegationDid={tranquilDid}
		activeTab="overview"
		content={organizationContent}
	/>
</Story>

<Story
	name="Organization overview as controller"
	asChild
	play={organizationAsController}
	parameters={{ auth: { respond: mintServiceAuth } }}
>
	<ProfileChrome
		{identity}
		profile={organizationProfile}
		loadedCounts={counts}
		viewerFollowRkey={null}
		notJoined={false}
		bobbinUrl="https://bobbin.example.test"
		delegationDid={tranquilDid}
		activeTab="overview"
		content={organizationContent}
	/>
</Story>

<Story name="Flagged user" asChild parameters={{ auth: true }}>
	<ProfileChrome
		{identity}
		{profile}
		loadedCounts={counts}
		notJoined={false}
		bobbinUrl="https://bobbin.example.test"
		activeTab="overview"
		moderation={{ level: "warn", target: identity.did }}
		{content}
	/>
</Story>

<Story name="Hidden user" asChild parameters={{ auth: true }}>
	<ProfileChrome
		{identity}
		{profile}
		loadedCounts={counts}
		notJoined={false}
		bobbinUrl="https://bobbin.example.test"
		activeTab="overview"
		moderation={{ level: "hide", target: identity.did }}
		{content}
	/>
</Story>

<Story
	name="Own hidden profile"
	asChild
	parameters={{ auth: { accounts: [{ did: identity.did, handle: identity.handle }] } }}
>
	<ProfileChrome
		{identity}
		{profile}
		loadedCounts={counts}
		notJoined={false}
		bobbinUrl="https://bobbin.example.test"
		activeTab="overview"
		moderation={{ level: "hide", target: identity.did }}
		{content}
	/>
</Story>

<Story name="Hidden user on another tab" asChild parameters={{ auth: true }}>
	<ProfileChrome
		{identity}
		{profile}
		loadedCounts={counts}
		notJoined={false}
		bobbinUrl="https://bobbin.example.test"
		activeTab="repos"
		moderation={{ level: "hide", target: identity.did }}
		{content}
	/>
</Story>

<Story name="Flagged profile record" asChild parameters={{ auth: true }}>
	<ProfileChrome
		{identity}
		{profile}
		loadedCounts={counts}
		notJoined={false}
		bobbinUrl="https://bobbin.example.test"
		activeTab="overview"
		moderation={{ level: "warn", target: profileUri }}
		{content}
	/>
</Story>
