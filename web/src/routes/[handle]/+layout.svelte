<script module lang="ts">
	import { SvelteMap } from "svelte/reactivity";

	const organizations = new SvelteMap<string, boolean>();
</script>

<script lang="ts">
	import { goto } from "$app/navigation";
	import { isRedirect } from "@sveltejs/kit";
	import { page } from "$app/state";
	import type { ResolvedPathname } from "$app/types";
	import { canonicalHandle } from "#lib/api/identity.ts";
	import type { Moderation } from "#lib/api/moderationLabels.ts";
	import type { ProfileRecord } from "#lib/api/records.ts";
	import Error from "#lib/components/ui/Error.svelte";
	import Pending from "#lib/components/ui/Pending.svelte";
	import ProfileChrome from "#lib/components/profile/ProfileChrome.svelte";
	import UserProfileChrome from "#lib/components/profile/UserProfileChrome.svelte";
	import OrganizationChrome from "#lib/components/profile/organization/OrganizationChrome.svelte";
	import ProfileTabSample from "#lib/components/profile/ProfileTabSample.svelte";
	import {
		identity as sampleIdentity,
		profile as sampleProfile,
		counts as sampleCounts,
		organizationProfile as sampleOrganization
	} from "#lib/components/profile/ProfileChrome.samples.ts";
	import { joined } from "#lib/joined.ts";
	import Skeleton from "#lib/components/ui/Skeleton.svelte";
	import Meta from "#lib/components/seo/Meta.svelte";
	import { profileCard } from "#lib/seo/og.ts";

	let { children, data } = $props();

	const tabParam = $derived(page.url.searchParams.get("tab") ?? "overview");
	const activeTab = $derived(
		["repos", "starred", "strings", "vouches", "followers", "following", "settings"].includes(
			tabParam
		)
			? tabParam
			: "overview"
	);

	// bare data accesses can see mid-commit state across child reads, derived stays coherent
	const identity = $derived(data.identity);
	const profile = $derived(data.profile);
	const counts = $derived(data.counts);
	const viewerFollowRkey = $derived(data.viewerFollowRkey);
	const notJoined = $derived(data.notJoined);

	const shell = $derived(
		joined(identity, profile, counts, viewerFollowRkey, notJoined, data.moderation)
	);

	const rawHandle = $derived(decodeURIComponent(page.params.handle ?? ""));

	let knownProfile = $state<{ handle: string; organization: boolean } | null>(null);
	$effect(() => {
		const handle = rawHandle;
		let active = true;
		void Promise.resolve(profile)
			.then((loaded) => {
				const organization = loaded?.isOrganization === true;
				organizations.set(handle, organization);
				if (active) knownProfile = { handle, organization };
			})
			.catch(() => {});
		return () => {
			active = false;
		};
	});
	const organizationShell = $derived(
		!(profile instanceof Promise)
			? profile?.isOrganization === true
			: knownProfile?.handle === rawHandle
				? knownProfile.organization
				: (organizations.get(rawHandle) ?? false)
	);

	const headOf = (
		handle: string,
		profile: ProfileRecord | null,
		moderation: Moderation | undefined
	) => {
		const shown = moderation === undefined ? profile : null;
		const displayName =
			((shown as Record<string, unknown> | null)?.displayName as string | undefined) ||
			shown?.preferredHandle ||
			handle;
		const bio = shown?.description?.trim();
		const canonical = `https://tangled.org/${handle}`;
		return {
			shown,
			title: `${displayName} (@${handle}) · Tangled`,
			description: bio || `Check out @${handle} on Tangled.`,
			canonical,
			jsonLd: {
				"@context": "https://schema.org",
				"@type": "Person",
				name: displayName,
				alternateName: `@${handle}`,
				url: canonical,
				...(bio ? { description: bio } : {})
			}
		};
	};

	// kit's HttpError is not an Error subclass, the message lives on body
	const failureLabel = (cause: unknown): string => {
		if (typeof cause === "object" && cause !== null) {
			const httpMessage = (cause as { body?: { message?: unknown } }).body?.message;
			if (typeof httpMessage === "string") return httpMessage;
			if ("message" in cause && typeof cause.message === "string") return cause.message;
		}
		return "Couldn't load this profile";
	};

	// client navigations stream identity, so canonical redirects happen here once resolved
	$effect(() => {
		const pending = data.identity;
		if (!(pending instanceof Promise)) return;
		const identifier = decodeURIComponent(page.params.handle ?? "");
		const search = page.url.search;
		const suffix = page.url.pathname.split("/").slice(2).join("/");
		const hash = page.url.hash;
		void pending
			.then((resolved) => {
				const canonical = canonicalHandle(resolved.handle);
				if (canonical && identifier.toLowerCase() !== canonical.toLowerCase()) {
					goto(
						`/${canonical}${suffix ? `/${suffix}` : ""}${search}${hash}` as ResolvedPathname
					);
				}
			})
			.catch((cause: unknown) => {
				if (isRedirect(cause))
					void goto(cause.location as ResolvedPathname, { replaceState: true });
			});
	});
</script>

{#if activeTab === "settings"}
	<Meta noindex title="Organization settings" />
{:else}
	<Pending>
		{#snippet failed()}
			{@const head = headOf(rawHandle, null, undefined)}
			<Meta title={head.title} description={head.description} canonical={head.canonical} />
		{/snippet}
		{@const resolvedIdentity = await data.identity}
		{@const head = headOf(resolvedIdentity.handle, await data.profile, await data.moderation)}
		{@const activity = page.data.overview ? await page.data.overview.activity : undefined}
		<Meta
			title={head.title}
			description={head.description}
			canonical={head.canonical}
			type="profile"
			jsonLd={head.jsonLd}
			image={profileCard(
				resolvedIdentity,
				head.shown,
				await data.counts,
				activity,
				data.publicConfig.ogreUrl
			)}
		/>
	</Pending>
{/if}

{#snippet sampleContent()}
	<ProfileTabSample tab={activeTab} organization={organizationShell} />
{/snippet}

{#snippet profileSkeleton()}
	<Skeleton loading label="Loading profile">
		{#if organizationShell}
			<OrganizationChrome
				identity={sampleIdentity}
				profile={sampleOrganization}
				counts={sampleCounts}
				{activeTab}
				content={sampleContent}
			/>
		{:else}
			<UserProfileChrome
				identity={sampleIdentity}
				profile={sampleProfile}
				counts={sampleCounts}
				viewerVouch={null}
				networkVouches={[]}
				{activeTab}
				content={sampleContent}
			/>
		{/if}
	</Skeleton>
{/snippet}

<section class="mx-auto w-full max-w-page py-xl max-sm:px-0.5">
	<!-- remount on navigation, svelte only paints a pending snippet when the boundary is new -->
	{#key page.params.handle}
		<Pending skeleton={profileSkeleton}>
			{#snippet failed(cause: unknown)}
				{#if isRedirect(cause)}
					{@render profileSkeleton()}
				{:else}
					<div class="px-md py-2xl">
						<Error size="large" label={failureLabel(cause)} />
					</div>
				{/if}
			{/snippet}
			{@const [
				loadedIdentity,
				loadedProfile,
				loadedCounts,
				loadedFollowRkey,
				loadedNotJoined,
				loadedModeration
			] = await shell}
			<ProfileChrome
				identity={loadedIdentity}
				profile={loadedProfile}
				{loadedCounts}
				viewerFollowRkey={loadedFollowRkey}
				notJoined={loadedNotJoined}
				moderation={loadedModeration}
				bobbinUrl={data.publicConfig.bobbinUrl}
				delegationDid={data.publicConfig.delegationDid}
				{activeTab}
				content={children}
			/>
		</Pending>
	{/key}
</section>
