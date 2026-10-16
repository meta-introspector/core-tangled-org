<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import ProfilePopover from "#lib/components/profile/ProfilePopover.svelte";
	import Avatar from "#lib/components/ui/Avatar.svelte";
	import type { ProfileCardData, NetworkVouch } from "#lib/components/profile/types.ts";

	// the trigger's own display handle — the card resolves its own from the did
	const HANDLE = "example.tngl.sh";
	const DID = "did:plc:3p7ejjxnufohsygt5vbyxb2i" as const;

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
		isSelf: false
	};

	const networkVouches: NetworkVouch[] = [
		{ did: "did:plc:bob", handle: "bob.tngl.sh", kind: "vouch" },
		{ did: "did:plc:charlie", handle: "charlie.tngl.sh", kind: "vouch" },
		{ did: "did:plc:dave", handle: "dave.tngl.sh", kind: "denounce" }
	];

	// a sparse profile: no bio, no pronouns, small counts
	const minimalCard: ProfileCardData = {
		did: DID,
		handle: "newcomer.tngl.sh",
		followers: 3,
		following: 27,
		viewerFollowRkey: null,
		isSelf: false
	};

	const popularCard: ProfileCardData = {
		...fullCard,
		handle: "popular.tngl.sh",
		followers: 128_400,
		following: 1_200_000
	};

	const flaggedCard: ProfileCardData = {
		...fullCard,
		moderation: { level: "warn", target: DID }
	};
	const hiddenCard: ProfileCardData = {
		...fullCard,
		moderation: { level: "hide", target: DID }
	};
	const flaggedProfileCard: ProfileCardData = {
		...fullCard,
		moderation: {
			level: "warn",
			target: "at://did:plc:3p7ejjxnufohsygt5vbyxb2i/org.tangled.actor.profile/self"
		}
	};

	const { Story } = defineMeta({
		title: "Profile/ProfilePopover",
		component: ProfilePopover,
		tags: ["autodocs"],
		args: {
			identifier: DID
		}
	});
</script>

<Story name="Avatar trigger" parameters={{ auth: true }}>
	{#snippet template(args)}
		<div class="flex justify-center p-24">
			<ProfilePopover
				identifier={args.identifier}
				preview={{ card: fullCard, networkVouches }}
			>
				<Avatar did={args.identifier} handle={HANDLE} size="large" />
			</ProfilePopover>
		</div>
	{/snippet}
</Story>

<Story name="Name trigger" parameters={{ auth: true }}>
	{#snippet template(args)}
		<div class="flex justify-center p-24">
			<ProfilePopover
				identifier={args.identifier}
				preview={{ card: fullCard, networkVouches }}
			>
				<span class="font-bold hover:underline">{HANDLE}</span>
			</ProfilePopover>
		</div>
	{/snippet}
</Story>

<Story name="Minimal card" parameters={{ auth: true }}>
	{#snippet template()}
		<div class="flex justify-center p-24">
			<ProfilePopover identifier={minimalCard.did} preview={{ card: minimalCard }}>
				<Avatar did={minimalCard.did} handle={minimalCard.handle} size="large" />
			</ProfilePopover>
		</div>
	{/snippet}
</Story>

<Story name="Signed out" parameters={{ auth: false }}>
	{#snippet template(args)}
		<div class="flex justify-center p-24">
			<ProfilePopover identifier={args.identifier} preview={{ card: fullCard }}>
				<Avatar did={args.identifier} handle={HANDLE} size="large" />
			</ProfilePopover>
		</div>
	{/snippet}
</Story>

<Story name="Disabled" parameters={{ auth: true }}>
	{#snippet template(args)}
		<div class="flex justify-center p-24">
			<ProfilePopover identifier={args.identifier} disabled preview={{ card: fullCard }}>
				<Avatar did={args.identifier} handle={HANDLE} size="large" />
			</ProfilePopover>
		</div>
	{/snippet}
</Story>

<Story name="Large counts" parameters={{ auth: true }}>
	{#snippet template()}
		<div class="flex justify-center p-24">
			<ProfilePopover
				identifier={popularCard.did}
				preview={{ card: popularCard, networkVouches }}
			>
				<Avatar did={popularCard.did} handle={popularCard.handle} size="large" />
			</ProfilePopover>
		</div>
	{/snippet}
</Story>

<Story name="Flagged" parameters={{ auth: true }}>
	{#snippet template(args)}
		<div class="flex justify-center p-24">
			<ProfilePopover
				identifier={args.identifier}
				preview={{ card: flaggedCard, networkVouches }}
			>
				<Avatar did={args.identifier} handle={HANDLE} size="large" />
			</ProfilePopover>
		</div>
	{/snippet}
</Story>

<Story name="Hidden" parameters={{ auth: true }}>
	{#snippet template(args)}
		<div class="flex justify-center p-24">
			<ProfilePopover identifier={args.identifier} preview={{ card: hiddenCard }}>
				<Avatar did={args.identifier} handle={HANDLE} size="large" />
			</ProfilePopover>
		</div>
	{/snippet}
</Story>

<Story name="Flagged profile record" parameters={{ auth: true }}>
	{#snippet template(args)}
		<div class="flex justify-center p-24">
			<ProfilePopover identifier={args.identifier} preview={{ card: flaggedProfileCard }}>
				<Avatar did={args.identifier} handle={HANDLE} size="large" />
			</ProfilePopover>
		</div>
	{/snippet}
</Story>
