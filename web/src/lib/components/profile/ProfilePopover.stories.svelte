<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import MockAuthProvider from "$lib/components/testing/MockAuthProvider.svelte";
	import ProfilePopover from "./ProfilePopover.svelte";
	import Avatar from "$lib/components/ui/Avatar.svelte";
	import type { ProfileCardData, NetworkVouch } from "./types";

	// the trigger shows this handle. the card resolves its own handle from the did.
	const HANDLE = "example.tngl.sh";
	const DID = "did:plc:3p7ejjxnufohsygt5vbyxb2i";

	// the mock payloads fill the card with data, so it renders without a network connection.
	// pass one through `preview` to skip the bobbin fetch. leave it out to show the live
	// loading and error path when a real app runs.
	const fullCard: ProfileCardData = {
		did: DID,
		handle: HANDLE,
		description:
			"building things at tangled. into distributed systems, rust, and the occasional overengineered side project.",
		pronouns: "they/them",
		followers: 1284,
		following: 312,
		viewerFollowRkey: null,
		isSelf: false,
		viewerVouch: null
	};

	const networkVouches: NetworkVouch[] = [
		{ did: "did:plc:bob", handle: "bob.tngl.sh", kind: "vouch" },
		{ did: "did:plc:carol", handle: "carol.tngl.sh", kind: "vouch" },
		{ did: "did:plc:dave", handle: "dave.tngl.sh", kind: "denounce" }
	];

	// a profile with no bio, no pronouns, and small counts
	const minimalCard: ProfileCardData = {
		did: DID,
		handle: "newcomer.tngl.sh",
		followers: 3,
		following: 27,
		viewerFollowRkey: null,
		isSelf: false,
		viewerVouch: null
	};

	const { Story } = defineMeta({
		title: "Profile/ProfilePopover",
		component: ProfilePopover,
		tags: ["autodocs"],
		args: {
			did: DID
		}
	});
</script>

<!-- a full card behind an avatar trigger -->
<Story name="Avatar trigger">
	{#snippet template(args)}
		<MockAuthProvider>
			<div class="flex justify-center p-24">
				<ProfilePopover did={args.did} preview={{ card: fullCard, networkVouches }}>
					<Avatar did={args.did} handle={HANDLE} size="large" />
				</ProfilePopover>
			</div>
		</MockAuthProvider>
	{/snippet}
</Story>

<!-- the same full card behind an inline handle -->
<Story name="Name trigger">
	{#snippet template(args)}
		<MockAuthProvider>
			<div class="flex justify-center p-24">
				<ProfilePopover did={args.did} preview={{ card: fullCard, networkVouches }}>
					<span class="font-bold hover:underline">{HANDLE}</span>
				</ProfilePopover>
			</div>
		</MockAuthProvider>
	{/snippet}
</Story>

<!-- a card with no bio, no pronouns, and no network vouches -->
<Story name="Minimal card">
	{#snippet template()}
		<MockAuthProvider>
			<div class="flex justify-center p-24">
				<ProfilePopover did={minimalCard.did} preview={{ card: minimalCard }}>
					<Avatar did={minimalCard.did} handle={minimalCard.handle} size="large" />
				</ProfilePopover>
			</div>
		</MockAuthProvider>
	{/snippet}
</Story>

<!-- a signed-out viewer: follow becomes a login link, and the vouch button is hidden -->
<Story name="Signed out">
	{#snippet template(args)}
		<MockAuthProvider signedIn={false}>
			<div class="flex justify-center p-24">
				<ProfilePopover did={args.did} preview={{ card: fullCard }}>
					<Avatar did={args.did} handle={HANDLE} size="large" />
				</ProfilePopover>
			</div>
		</MockAuthProvider>
	{/snippet}
</Story>

<!-- the disabled prop skips the card, without a change to the markup around the trigger -->
<Story name="Disabled">
	{#snippet template(args)}
		<MockAuthProvider>
			<div class="flex justify-center p-24">
				<ProfilePopover did={args.did} disabled preview={{ card: fullCard }}>
					<Avatar did={args.did} handle={HANDLE} size="large" />
				</ProfilePopover>
			</div>
		</MockAuthProvider>
	{/snippet}
</Story>
