<script lang="ts">
	import { goto } from "$app/navigation";
	import { page } from "$app/state";
	import type { ResolvedPathname } from "$app/types";
	import type { Moderation } from "$lib/api/moderationLabels";
	import type { ProfileRecord } from "$lib/api/records";
	import Error from "$lib/components/ui/Error.svelte";
	import Pending from "$lib/components/ui/Pending.svelte";
	import ProfileShell from "$lib/components/profile/ProfileShell.svelte";
	import Meta from "$lib/components/seo/Meta.svelte";
	import Bones from "$lib/components/ui/Bones.svelte";
	import profileProfilechromeSkeletonFixture from "$lib/bones/profile-profilechrome--skeleton-fixture.bones.json";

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

	const synchronousProfile = $derived(data.profile instanceof Promise ? null : data.profile);
	let asyncProfile = $state<ProfileRecord | null>(null);
	$effect(() => {
		let active = true;
		void Promise.resolve(data.profile)
			.then((res) => {
				if (active) asyncProfile = res;
			})
			.catch(() => {});
		return () => {
			active = false;
		};
	});
	const resolvedProfile = $derived(asyncProfile ?? synchronousProfile);

	const synchronousIdentity = $derived(data.identity instanceof Promise ? null : data.identity);
	let asyncIdentity = $state<{ did: string; handle: string } | null>(null);
	$effect(() => {
		let active = true;
		void Promise.resolve(data.identity)
			.then((res) => {
				if (active) asyncIdentity = res;
			})
			.catch(() => {});
		return () => {
			active = false;
		};
	});
	const resolvedIdentity = $derived(asyncIdentity ?? synchronousIdentity);

	const synchronousModeration = $derived(
		data.moderation instanceof Promise ? undefined : data.moderation
	);
	let asyncModeration = $state<Moderation | undefined>();
	$effect(() => {
		let active = true;
		void Promise.resolve(data.moderation)
			.then((res) => {
				if (active) asyncModeration = res;
			})
			.catch(() => {});
		return () => {
			active = false;
		};
	});
	const labeled = $derived((asyncModeration ?? synchronousModeration) !== undefined);

	const rawHandle = $derived(decodeURIComponent(page.params.handle ?? ""));
	const handle = $derived(resolvedIdentity?.handle ?? rawHandle);
	const shownProfile = $derived(labeled ? null : resolvedProfile);
	const displayName = $derived(
		((shownProfile as Record<string, unknown> | null)?.displayName as string | undefined) ||
			shownProfile?.preferredHandle ||
			handle
	);
	const profileBio = $derived(shownProfile?.description?.trim());
	const metaDescription = $derived(
		profileBio && profileBio.length > 0
			? profileBio
			: `Check out @${handle} on Tangled, the social coding platform.`
	);
	const pageTitle = $derived(`${displayName || handle} (@${handle}) · Tangled`);
	const canonicalUrl = $derived(`https://tangled.org/${handle}`);

	const personSchema = $derived({
		"@context": "https://schema.org",
		"@type": "Person",
		name: displayName || handle,
		alternateName: `@${handle}`,
		url: canonicalUrl,
		...(profileBio ? { description: profileBio } : {})
	});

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
				const canonical = resolved.handle.endsWith(".invalid") ? null : resolved.handle;
				if (canonical && identifier.toLowerCase() !== canonical.toLowerCase()) {
					goto(
						`/${canonical}${suffix ? `/${suffix}` : ""}${search}${hash}` as ResolvedPathname
					);
				}
			})
			// failures surface through the error boundary instead
			.catch(() => {});
	});
</script>

{#if activeTab === "settings"}
	<Meta noindex title="Organization settings" />
{:else}
	<Meta
		title={pageTitle}
		description={metaDescription}
		canonical={canonicalUrl}
		type="profile"
		jsonLd={personSchema}
	/>
{/if}

<section class="mx-auto w-full max-w-page py-xl">
	<!-- remount on navigation, svelte only paints a pending snippet when the boundary is new -->
	{#key page.params.handle}
		<Pending>
			{#snippet skeleton()}
				<Bones capture={profileProfilechromeSkeletonFixture} />
			{/snippet}
			{#snippet failed(cause: unknown)}
				<div class="px-md py-2xl">
					<Error size="large" label={failureLabel(cause)} />
				</div>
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
