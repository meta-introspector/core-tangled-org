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
	import ProfileShell from "#lib/components/profile/ProfileShell.svelte";
	import Meta from "#lib/components/seo/Meta.svelte";
	import { profileCard } from "#lib/seo/og.ts";
	import Bones from "#lib/components/ui/Bones.svelte";
	import profileProfilechromeSkeletonFixture from "#lib/bones/profile-profilechrome--skeleton-fixture.bones.json";
	import bonesProfiletabsSkeletonFixture from "#lib/bones/bones-profiletabs--skeleton-fixture.bones.json";
	import Card from "#lib/components/ui/Card.svelte";
	import ProfileTabSkeleton from "#lib/components/profile/ProfileTabSkeleton.svelte";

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

	const rawHandle = $derived(decodeURIComponent(page.params.handle ?? ""));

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

{#snippet chromeSkeleton()}
	{#if activeTab === "overview"}
		<Bones capture={profileProfilechromeSkeletonFixture} />
	{:else}
		<Bones capture={bonesProfiletabsSkeletonFixture} />
		<Card padding="none" class="overflow-hidden">
			<div class="p-md"><ProfileTabSkeleton tab={activeTab} /></div>
		</Card>
	{/if}
{/snippet}

<section class="mx-auto w-full max-w-page py-xl max-sm:px-0.5">
	<!-- remount on navigation, svelte only paints a pending snippet when the boundary is new -->
	{#key page.params.handle}
		<Pending>
			{#snippet skeleton()}
				{@render chromeSkeleton()}
			{/snippet}
			{#snippet failed(cause: unknown)}
				{#if isRedirect(cause)}
					{@render chromeSkeleton()}
				{:else}
					<div class="px-md py-2xl">
						<Error size="large" label={failureLabel(cause)} />
					</div>
				{/if}
			{/snippet}
			<ProfileShell
				{identity}
				{profile}
				{counts}
				{viewerFollowRkey}
				{notJoined}
				moderation={data.moderation}
				bobbinUrl={data.publicConfig.bobbinUrl}
				delegationDid={data.publicConfig.delegationDid}
				{activeTab}
				content={children}
			/>
		</Pending>
	{/key}
</section>
