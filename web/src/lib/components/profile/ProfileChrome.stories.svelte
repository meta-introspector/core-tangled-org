<script module lang="ts">
	import { activityCommitRepos } from "#storybook/activityCommitRepos.ts";
	import { activityDate } from "#storybook/activityDate.ts";
	import { defineMeta, type StoryContext } from "@storybook/addon-svelte-csf";
	import type { Did, Handle } from "@atcute/lexicons/syntax";
	import { expect, waitFor, within } from "storybook/test";
	import type { CanonicalResourceUri } from "@atcute/lexicons/syntax";
	import OrganizationOverviewTab from "#lib/components/profile/organization/OrganizationOverviewTab.svelte";
	import { clear as clearCache } from "#lib/api/cache.ts";
	import ProfileChrome from "#lib/components/profile/ProfileChrome.svelte";
	import { installPendingOnboarding } from "#storybook/pendingOnboarding.ts";
	import { expectSteady, frame } from "#storybook/arrival.ts";
	import OverviewTab from "#lib/components/profile/tabs/OverviewTab.svelte";
	import type { ProfileRecord } from "#lib/api/records.ts";
	import type {
		ProfileActivityData,
		ProfileCounts,
		RepoCardData
	} from "#lib/components/profile/types.ts";

	const identity = { did: "did:plc:david", handle: "david.tngl.sh" } satisfies {
		did: Did;
		handle: Handle;
	};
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
	const pinnedProfile = {
		...profile,
		pinnedRepositories: repos.slice(0, 3).map((repo) => repo.repoDid)
	} as ProfileRecord;
	const manifests = repos.slice(0, 8).map((repo) => ({
		uri: `at://${repo.repoDid}/org.tangled.repo.manifest/self`,
		value: {
			declaration: { owner: identity.did, name: repo.name },
			description: repo.description,
			createdAt: repo.createdAt
		}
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
				commitRepos: activityCommitRepos(monthsAgo, month.commits),
				repos: Array.from({ length: month.repos }, (_, repo) => ({
					repoDid: `did:plc:repo-${monthsAgo}-${repo}`,
					ownerDid: identity.did,
					ownerHandle: identity.handle,
					name: `${["knot", "spindle", "bobbin"][repo % 3]}-${monthsAgo}${repo}`,
					forked: repo % 3 === 2,
					createdAt: activityDate(monthsAgo, repo)
				})),
				issues: Array.from({ length: month.issues }, (_, issue) => ({
					uri: `at://${identity.did}/sh.tangled.repo.issue/${monthsAgo * 100 + issue + 1}`,
					rkey: `${monthsAgo * 100 + issue + 1}`,
					title: "Knot mirror drops refs after a force push",
					state: issue % 3 === 0 ? ("closed" as const) : ("open" as const),
					createdAt: activityDate(monthsAgo, issue + 1),
					repo: {
						repoDid: "did:plc:core",
						ownerDid: "did:plc:tangled",
						ownerHandle: "tangled.org",
						name: "core"
					}
				})),
				pulls: Array.from({ length: month.pulls }, (_, pull) => ({
					uri: `at://${identity.did}/sh.tangled.repo.pull/${monthsAgo * 100 + pull + 1}`,
					rkey: `${monthsAgo * 100 + pull + 1}`,
					title: "Derive activity geometry from the measured width",
					state: pull % 4 === 3 ? ("open" as const) : ("merged" as const),
					createdAt: activityDate(monthsAgo, pull + 2),
					repo: {
						repoDid: "did:plc:core",
						ownerDid: "did:plc:tangled",
						ownerHandle: "tangled.org",
						name: "core"
					}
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
			if (new URL(url).pathname === "/xrpc/org.tangled.bobbin.awaitRecord")
				return Response.json({ status: "indexed" });
			if (new URL(url).pathname === "/xrpc/org.tangled.query.enrichResponse") {
				const { subject, author } = JSON.parse(String(init?.body)).params;
				const items = [subject, author].includes(identity.did) ? manifests : [];
				return Response.json({ output: { items, hits: items }, data: {} });
			}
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

	const VOUCH_DELAY = 400;
	const installLateVouches = (viewerKind: "vouch" | "denounce") => () => {
		const vouchers = [
			{ did: "did:plc:erin", handle: "erin.tngl.sh", kind: "vouch" },
			{ did: "did:plc:frank", handle: "frank.tngl.sh", kind: "vouch" },
			{ did: "did:plc:alice", handle: "alice.tngl.sh", kind: viewerKind }
		];
		const restore = installFetchMock();
		const original = window.fetch;
		window.fetch = async (input, init) => {
			const url = new URL(String(input instanceof Request ? input.url : input));
			if (url.pathname === "/xrpc/org.tangled.graph.listNetworkVouches") {
				await new Promise((resolve) => setTimeout(resolve, VOUCH_DELAY));
				return Response.json({
					items: vouchers.map((voucher) => ({
						actor: identity.did,
						uri: `at://${voucher.did}/sh.tangled.graph.vouch/${identity.did}`,
						value: {
							kind: voucher.kind,
							subject: identity.did,
							createdAt: "2026-10-01T00:00:00Z"
						}
					}))
				});
			}
			if (url.pathname === "/xrpc/blue.microcosm.identity.resolveMiniDoc") {
				const voucher = vouchers.find((v) => v.did === url.searchParams.get("identifier"));
				if (voucher) return Response.json({ ...voucher, pds: "https://pds.example.test" });
			}
			return original(input, init);
		};
		return () => {
			window.fetch = original;
			restore();
		};
	};
	const vouchesArrive = async ({ canvas }: PlayContext) => {
		await Promise.all([...document.fonts].map((font) => font.load()));
		await expect(window.innerWidth).toBeGreaterThanOrEqual(640);
		const activity = await canvas.findByRole("heading", { name: "Activity" });
		const follow = canvas.getByRole("button", { name: "Follow" });
		const tops: number[] = [];
		const lefts: number[] = [];
		const start = performance.now();
		while (performance.now() - start < VOUCH_DELAY + 800) {
			await frame();
			tops.push(activity.getBoundingClientRect().top);
			lefts.push(follow.getBoundingClientRect().left);
		}
		await expect(canvas.getByRole("link", { name: /Vouched for by 2 users/ })).toBeVisible();
		await expect(canvas.getByTestId("vouchTrigger")).toHaveAttribute(
			"data-standing",
			"denounce"
		);
		expect(Math.max(...lefts) - Math.min(...lefts)).toBeLessThan(0.5);
		expect(tops.at(-1)).toBeGreaterThan(tops[0]!);
		expectSteady(tops);
	};
	const followAndVouchApart = async ({ canvas }: PlayContext) => {
		await Promise.all([...document.fonts].map((font) => font.load()));
		const vouch = canvas.getByTestId("vouchTrigger");
		await waitFor(() => expect(vouch).toHaveAttribute("data-standing", "vouch"));
		const follow = canvas.getByRole("button", { name: "Unfollow" });
		expect(follow.getBoundingClientRect().right).toBeLessThanOrEqual(
			vouch.getBoundingClientRect().left
		);
	};

	const ownProfile = { auth: { accounts: [{ did: identity.did, handle: identity.handle }] } };
	const pinnedOrder = (canvas: PlayContext["canvas"]) =>
		canvas.getAllByTestId("pinnedRepo").map((item) => item.getAttribute("data-key"));
	const editingPins = async ({
		canvas,
		userEvent
	}: Pick<StoryContext<Record<string, unknown>>, "canvas" | "userEvent">) => {
		await userEvent.click(canvas.getByRole("button", { name: "Edit profile" }));
		await expect(canvas.getByRole("textbox", { name: "Bio" })).toHaveValue(profile.description);
		await expect(pinnedOrder(canvas)).toEqual([
			"did:plc:repo0",
			"did:plc:repo1",
			"did:plc:repo2"
		]);

		const second = within(canvas.getAllByTestId("pinnedRepo")[1]);
		await userEvent.click(second.getByRole("button", { name: /Reorder repository-1/ }));
		await userEvent.keyboard("{ArrowLeft}");
		await waitFor(() =>
			expect(pinnedOrder(canvas)).toEqual(["did:plc:repo1", "did:plc:repo0", "did:plc:repo2"])
		);
		await userEvent.click(canvas.getByRole("button", { name: "Unpin repository-2" }));
		await waitFor(() =>
			expect(pinnedOrder(canvas)).toEqual(["did:plc:repo1", "did:plc:repo0"])
		);

		await userEvent.click(canvas.getByRole("button", { name: "Pin a repository" }));
		await userEvent.click(await canvas.findByRole("option", { name: /repository-5/ }));
		await waitFor(() =>
			expect(pinnedOrder(canvas)).toEqual(["did:plc:repo1", "did:plc:repo0", "did:plc:repo5"])
		);
	};

	let written: ProfileRecord | undefined;
	const savingProfile = {
		auth: {
			accounts: [{ did: identity.did, handle: identity.handle }],
			respond: (pathname: string, init: RequestInit) => {
				if (pathname !== "/xrpc/com.atproto.repo.putRecord")
					return Response.json({ error: "NotFound" }, { status: 404 });
				written = JSON.parse(String(init.body)).record;
				return Response.json({
					uri: profileUri,
					cid: "bafyreie5737gdxlw5i64vzichcalba3z2v5n6icifvx5xytvske7mr3hpm"
				});
			}
		}
	};
	const savingPins = async ({
		canvas,
		userEvent
	}: Pick<StoryContext<Record<string, unknown>>, "canvas" | "userEvent">) => {
		await userEvent.click(canvas.getByRole("button", { name: "Edit profile" }));
		await userEvent.click(canvas.getByRole("button", { name: /Reorder repository-2/ }));
		await userEvent.keyboard("{ArrowUp}");
		await userEvent.click(canvas.getByRole("button", { name: "Unpin repository-0" }));
		await userEvent.click(canvas.getByRole("button", { name: "Save" }));

		await waitFor(() => expect(canvas.queryByTestId("pinnedRepo")).not.toBeInTheDocument());
		await expect(written?.pinnedRepositories).toEqual(["did:plc:repo2", "did:plc:repo1"]);
		await expect(written?.description).toBe(profile.description);
		const pinned = within(
			canvas.getByRole("heading", { name: "Pinned repositories" }).parentElement!
		);
		await expect(pinned.getAllByRole("link").map((link) => link.textContent?.trim())).toEqual([
			"repository-2",
			"repository-1",
			"View all repositories"
		]);
	};

	const { Story } = defineMeta({ title: "Profile/ProfileChrome", beforeEach: installFetchMock });
</script>

{#snippet content()}
	<OverviewTab
		pinned={repos.slice(0, 4)}
		{activity}
		handle={identity.handle}
		actor={identity.handle}
	/>
{/snippet}

{#snippet pinnedContent()}
	<OverviewTab
		pinned={repos.slice(0, 3)}
		{activity}
		handle={identity.handle}
		actor={identity.handle}
	/>
{/snippet}

{#snippet organizationContent()}
	<OrganizationOverviewTab pinned={repos.slice(0, 4)} actor={identity.handle} />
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
	name="Network vouches arrive"
	asChild
	beforeEach={installLateVouches("denounce")}
	parameters={{ auth: { respond: mintServiceAuth } }}
	play={vouchesArrive}
>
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
	name="Following and vouched"
	asChild
	beforeEach={installLateVouches("vouch")}
	parameters={{ auth: { respond: mintServiceAuth } }}
	play={followAndVouchApart}
>
	<ProfileChrome
		{identity}
		{profile}
		loadedCounts={counts}
		notJoined={false}
		viewerFollowRkey="3lfollow"
		bobbinUrl="https://bobbin.example.test"
		activeTab="overview"
		{content}
	/>
</Story>

<Story name="Not joined Tangled" asChild parameters={{ auth: true }}>
	<ProfileChrome
		{identity}
		profile={null}
		loadedCounts={{ ...counts, repos: 0, strings: 0, stars: 0, following: 0 }}
		notJoined
		bobbinUrl="https://bobbin.example.test"
		activeTab="overview"
		{content}
	/>
</Story>

<Story name="Skeleton fixture" asChild play={userOverview} parameters={{ auth: true }}>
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
	name="Onboarding nudge on your own profile"
	asChild
	beforeEach={installPendingOnboarding}
	parameters={{ auth: { ...ownProfile.auth, respond: mintServiceAuth } }}
	play={async ({ canvas }) => {
		await expect(await canvas.findByTestId("onboardingNudge")).toBeVisible();
	}}
>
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

<Story name="Editing your own profile" asChild play={editingPins} parameters={ownProfile}>
	<ProfileChrome
		{identity}
		profile={pinnedProfile}
		loadedCounts={counts}
		notJoined={false}
		bobbinUrl="https://bobbin.example.test"
		activeTab="overview"
		content={pinnedContent}
	/>
</Story>

<Story
	name="Saving pins from your own profile"
	asChild
	play={savingPins}
	parameters={savingProfile}
>
	<ProfileChrome
		{identity}
		profile={pinnedProfile}
		loadedCounts={counts}
		notJoined={false}
		bobbinUrl="https://bobbin.example.test"
		activeTab="overview"
		content={pinnedContent}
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
