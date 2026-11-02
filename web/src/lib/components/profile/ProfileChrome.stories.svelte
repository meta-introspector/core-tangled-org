<script module lang="ts">
	import { defineMeta, type StoryContext } from "@storybook/addon-svelte-csf";
	import { expect, waitFor, within } from "storybook/test";
	import type { CanonicalResourceUri } from "@atcute/lexicons/syntax";
	import OrganizationOverviewTab from "#lib/components/profile/organization/OrganizationOverviewTab.svelte";
	import { clear as clearCache } from "#lib/api/cache.ts";
	import ProfileChrome from "#lib/components/profile/ProfileChrome.svelte";
	import { installPendingOnboarding } from "#storybook/pendingOnboarding.ts";
	import { expectSteady, frame } from "#storybook/arrival.ts";
	import OverviewTab from "#lib/components/profile/tabs/OverviewTab.svelte";
	import RepoListTab from "#lib/components/profile/tabs/RepoListTab.svelte";
	import {
		sparseCounts,
		sparseIdentity,
		sparseProfile,
		worstCaseCounts,
		worstCaseIdentity,
		worstCaseOrganizationProfile,
		worstCaseProfile,
		worstCaseRepos
	} from "#fixtures/profileWorstCase.ts";
	import type { ProfileRecord } from "#lib/api/records.ts";
	import {
		identity,
		profile,
		counts,
		repos,
		activity
	} from "#lib/components/profile/ProfileChrome.samples.ts";

	const profileUri: CanonicalResourceUri = "at://did:plc:david/org.tangled.actor.profile/self";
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
		await expect(
			context.canvas.queryByRole("link", { name: "New repository" })
		).not.toBeInTheDocument();
	};
	const organizationAsController = async (context: PlayContext) => {
		await organizationOverview(context);
		const settings = await context.canvas.findByRole("link", { name: "Settings" });
		await expect(settings).toHaveAttribute("href", `/${identity.handle}?tab=settings`);
		const newRepo = await context.canvas.findByRole("link", { name: "New repository" });
		await expect(newRepo).toHaveAttribute("href", `/repo/new?owner=${identity.handle}`);
	};

	const tranquilDid = "did:web:tranquil.example";
	const mintServiceAuth = (pathname: string) =>
		pathname.startsWith("/xrpc/com.atproto.server.getServiceAuth")
			? Response.json({ token: "service-jwt" })
			: Response.json({ error: "NotFound" }, { status: 404 });
	const installFetchMock = () => {
		clearCache();
		const original = window.fetch;
		window.fetch = (async (input, init) => {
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
						},
						{
							did: worstCaseIdentity.did,
							handle: worstCaseIdentity.handle,
							grantedScopes: "atproto account:*?action=manage",
							grantedAt: "2026-01-01T00:00:00.000Z"
						},
						{
							did: sparseIdentity.did,
							handle: sparseIdentity.handle,
							grantedScopes: "atproto account:*?action=manage",
							grantedAt: "2026-01-01T00:00:00.000Z"
						}
					]
				});
			return original(input, init);
		}) as typeof fetch;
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
		window.fetch = (async (input, init) => {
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
		}) as typeof fetch;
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
		await expect(canvas.getByText(/Vouched for by 2 users/)).toBeVisible();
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
			canvas.getByRole("heading", { name: "Pinned repositories" }).closest("section")!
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
	<OrganizationOverviewTab
		pinned={repos.slice(0, 4)}
		actor={identity.handle}
		repos={counts.repos}
	/>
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

{#snippet worstCaseContent()}
	<OverviewTab
		pinned={worstCaseRepos.slice(0, 4)}
		{activity}
		handle={worstCaseIdentity.handle}
		actor={worstCaseIdentity.handle}
	/>
{/snippet}

{#snippet worstCaseOrganizationContent()}
	<OrganizationOverviewTab
		pinned={worstCaseRepos.slice(0, 4)}
		actor={worstCaseIdentity.handle}
		repos={worstCaseCounts.repos}
	/>
{/snippet}

{#snippet worstCaseReposContent()}
	<RepoListTab
		initialPage={1}
		initial={worstCaseRepos.slice(0, 30)}
		total={worstCaseCounts.repos}
		did={worstCaseIdentity.did}
		handle={worstCaseIdentity.handle}
	/>
{/snippet}

{#snippet sparseOrganizationContent()}
	<OrganizationOverviewTab pinned={[]} actor={sparseIdentity.handle} repos={sparseCounts.repos} />
{/snippet}

{#snippet sparseContent()}
	<OverviewTab
		pinned={[]}
		activity={{
			months: activity.months.map((month) => ({
				...month,
				commits: 0,
				repos: [],
				issues: [],
				pulls: []
			})),
			truncated: false
		}}
		handle={sparseIdentity.handle}
		actor={sparseIdentity.handle}
	/>
{/snippet}

<Story name="Worst case user" asChild parameters={{ auth: true }}>
	<ProfileChrome
		identity={worstCaseIdentity}
		profile={worstCaseProfile}
		loadedCounts={worstCaseCounts}
		notJoined={false}
		bobbinUrl="https://bobbin.example.test"
		activeTab="overview"
		content={worstCaseContent}
	/>
</Story>

<Story
	name="Worst case own profile"
	asChild
	parameters={{ auth: { accounts: [worstCaseIdentity] } }}
>
	<ProfileChrome
		identity={worstCaseIdentity}
		profile={worstCaseProfile}
		loadedCounts={worstCaseCounts}
		notJoined={false}
		bobbinUrl="https://bobbin.example.test"
		activeTab="overview"
		content={worstCaseContent}
	/>
</Story>

<Story name="Worst case organization" asChild parameters={{ auth: true }}>
	<ProfileChrome
		identity={worstCaseIdentity}
		profile={worstCaseOrganizationProfile}
		loadedCounts={{ ...worstCaseCounts, followers: 0 }}
		viewerFollowRkey={null}
		notJoined={false}
		bobbinUrl="https://bobbin.example.test"
		delegationDid={tranquilDid}
		activeTab="overview"
		content={worstCaseOrganizationContent}
	/>
</Story>

<Story
	name="Worst case organization as controller"
	asChild
	parameters={{ auth: { respond: mintServiceAuth } }}
>
	<ProfileChrome
		identity={worstCaseIdentity}
		profile={worstCaseOrganizationProfile}
		loadedCounts={worstCaseCounts}
		viewerFollowRkey={null}
		notJoined={false}
		bobbinUrl="https://bobbin.example.test"
		delegationDid={tranquilDid}
		activeTab="overview"
		content={worstCaseOrganizationContent}
	/>
</Story>

<Story
	name="Worst case repositories as controller"
	asChild
	parameters={{ auth: { respond: mintServiceAuth } }}
>
	<ProfileChrome
		identity={worstCaseIdentity}
		profile={worstCaseOrganizationProfile}
		loadedCounts={worstCaseCounts}
		viewerFollowRkey={null}
		notJoined={false}
		bobbinUrl="https://bobbin.example.test"
		delegationDid={tranquilDid}
		activeTab="repos"
		content={worstCaseReposContent}
	/>
</Story>

<Story name="Sparse user" asChild parameters={{ auth: true }}>
	<ProfileChrome
		identity={sparseIdentity}
		profile={sparseProfile}
		loadedCounts={sparseCounts}
		notJoined={false}
		bobbinUrl="https://bobbin.example.test"
		activeTab="overview"
		content={sparseContent}
	/>
</Story>

<Story name="Sparse organization" asChild parameters={{ auth: true }}>
	<ProfileChrome
		identity={sparseIdentity}
		profile={{ ...sparseProfile, isOrganization: true }}
		loadedCounts={sparseCounts}
		viewerFollowRkey={null}
		notJoined={false}
		bobbinUrl="https://bobbin.example.test"
		delegationDid={tranquilDid}
		activeTab="overview"
		content={sparseOrganizationContent}
	/>
</Story>

<Story name="Maxed out organization" asChild parameters={{ auth: { respond: mintServiceAuth } }}>
	<ProfileChrome
		identity={worstCaseIdentity}
		profile={worstCaseOrganizationProfile}
		loadedCounts={{ ...worstCaseCounts, followers: 1_284_567 }}
		viewerFollowRkey={null}
		notJoined={false}
		bobbinUrl="https://bobbin.example.test"
		delegationDid={tranquilDid}
		activeTab="overview"
		content={worstCaseOrganizationContent}
	/>
</Story>

<Story
	name="Sparse organization as controller"
	asChild
	parameters={{ auth: { respond: mintServiceAuth } }}
>
	<ProfileChrome
		identity={sparseIdentity}
		profile={{ ...sparseProfile, isOrganization: true }}
		loadedCounts={sparseCounts}
		viewerFollowRkey={null}
		notJoined={false}
		bobbinUrl="https://bobbin.example.test"
		delegationDid={tranquilDid}
		activeTab="overview"
		content={sparseOrganizationContent}
	/>
</Story>
