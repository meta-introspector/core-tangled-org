<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import MockAuthProvider from "$lib/components/testing/MockAuthProvider.svelte";
	import ProfilePopover from "./ProfilePopover.svelte";
	import Avatar from "$lib/components/ui/Avatar.svelte";
	import type { ProfileCardData, NetworkVouch } from "./types";

	// the trigger's own display handle — the card resolves its own from the did
	const HANDLE = "example.tngl.sh";
	const DID = "did:plc:3p7ejjxnufohsygt5vbyxb2i";

	// mock payloads so the card renders populated offline. pass one via `preview` to
	// skip the on-demand bobbin fetch; leave it off to exercise the live loading/error
	// path against a running app.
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

	// a sparse profile: no bio, no pronouns, small counts
	const minimalCard: ProfileCardData = {
		did: DID,
		handle: "newcomer.tngl.sh",
		followers: 3,
		following: 27,
		viewerFollowRkey: null,
		isSelf: false,
		viewerVouch: null
	};

	// counts big enough to abbreviate in the card's follower row
	const popularCard: ProfileCardData = {
		...fullCard,
		handle: "popular.tngl.sh",
		followers: 128_400,
		following: 1_200_000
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

<!-- populated card behind an avatar trigger -->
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

<!-- the same populated card behind an inline handle -->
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

<!-- sparse profile: no bio or pronouns, no network vouches -->
<Story name="Minimal card">
	{#snippet template()}
		<MockAuthProvider>
			<div class="flex justify-center p-24">
				<ProfilePopover did={minimalCard.did} preview={{ card: minimalCard }}>
					<Avatar
						did={minimalCard.did}
						handle={minimalCard.handle}
						size="large"
					/>
				</ProfilePopover>
			</div>
		</MockAuthProvider>
	{/snippet}
</Story>

<!-- signed-out viewer: follow becomes a login CTA, vouch button hidden -->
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

<!-- disabled skips the card without changing the markup around the trigger -->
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

<!-- large follow counts abbreviate instead of overflowing the card -->
<Story name="Large counts">
	{#snippet template()}
		<MockAuthProvider>
			<div class="flex justify-center p-24">
				<ProfilePopover
					did={popularCard.did}
					preview={{ card: popularCard, networkVouches }}
				>
					<Avatar did={popularCard.did} handle={popularCard.handle} size="large" />
				</ProfilePopover>
			</div>
		</MockAuthProvider>
	{/snippet}
</Story>
