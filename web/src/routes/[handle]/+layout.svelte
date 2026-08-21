<script lang="ts">
	import { goto } from "$app/navigation";
	import { page } from "$app/state";
	import type { ResolvedPathname } from "$app/types";
	import Error from "$lib/components/ui/Error.svelte";
	import Pending from "$lib/components/ui/Pending.svelte";
	import ProfileShell from "$lib/components/profile/ProfileShell.svelte";
	import Bones from "$lib/components/ui/Bones.svelte";
	import profileProfilechromeSkeletonFixture from "$lib/bones/profile-profilechrome--skeleton-fixture.bones.json";

	let { children, data } = $props();

	const tabParam = $derived(page.url.searchParams.get("tab") ?? "overview");
	const activeTab = $derived(
		["repos", "starred", "strings", "vouches"].includes(tabParam) ? tabParam : "overview"
	);

	// bare data accesses can see mid-commit state across child reads, derived stays coherent
	const identity = $derived(data.identity);
	const profile = $derived(data.profile);
	const counts = $derived(data.counts);
	const viewerFollowRkey = $derived(data.viewerFollowRkey);
	const viewerVouch = $derived(data.viewerVouch);
	const notJoined = $derived(data.notJoined);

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
		void pending
			.then((resolved) => {
				const canonical = resolved.handle.endsWith(".invalid") ? null : resolved.handle;
				if (canonical && identifier.toLowerCase() !== canonical.toLowerCase()) {
					goto(`/${canonical}${search}` as ResolvedPathname);
				}
			})
			// failures surface through the error boundary instead
			.catch(() => {});
	});
</script>

<svelte:head>
	<title>{decodeURIComponent(page.params.handle ?? "")} &middot; Tangled</title>
</svelte:head>

<section class="mx-auto w-full max-w-5xl py-6">
	<!-- remount on navigation, svelte only paints a pending snippet when the boundary is new -->
	{#key page.params.handle}
		<Pending>
			{#snippet skeleton()}
				<Bones capture={profileProfilechromeSkeletonFixture} />
			{/snippet}
			{#snippet failed(cause: unknown)}
				<div class="px-4 py-8">
					<Error size="large" label={failureLabel(cause)} />
				</div>
			{/snippet}
			<ProfileShell
				{identity}
				{profile}
				{counts}
				{viewerFollowRkey}
				{viewerVouch}
				{notJoined}
				bobbinUrl={data.publicConfig.bobbinUrl}
				{activeTab}
				content={children}
			/>
		</Pending>
	{/key}
</section>
