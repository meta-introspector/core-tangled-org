<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import { expect, fn, userEvent, waitFor, within } from "storybook/test";
	import NotificationItem from "$lib/components/notifications/NotificationItem.svelte";
	import { notifications } from "$lib/components/notifications/mock";
	import type { NotificationSummary } from "$lib/components/notifications/types";

	const mention = notifications[0];
	const starred = notifications[2];
	const merged = notifications[6];
	const followed = notifications[4];
	const collaboratorInvite = notifications[7];
	const orgInvite = notifications[8];

	const { Story } = defineMeta({
		title: "Notifications/NotificationItem",
		component: NotificationItem,
		tags: ["autodocs"],
		args: { notification: mention, onToggleRead: fn() }
	});

	const read = (n: NotificationSummary): NotificationSummary => ({ ...n, read: true });

	const frame =
		"grid grid-cols-[auto_1fr_auto] gap-x-md divide-y divide-border-default overflow-hidden rounded-md border border-border-default";

	const withdrawn = "no collaboration offer for you on this repo";

	const acceptancePublished = (pathname: string, init: RequestInit): Response => {
		if (pathname.includes("getServiceAuth")) {
			return Response.json({ token: "service-auth-jwt" });
		}
		if (pathname.includes("putRecord")) {
			const write = JSON.parse(String(init.body)) as {
				repo: string;
				collection: string;
				rkey: string;
			};
			return Response.json({
				uri: `at://${write.repo}/${write.collection}/${write.rkey}`,
				cid: "bafyreibfko5xzzdptcimcaql4tmsaffgr6jhreyjz3tv6nlh34si6k4u7e"
			});
		}
		return new Response(null, { status: 404 });
	};

	const withKnot = async (
		answer: Response,
		play: (calls: readonly string[]) => Promise<void>
	): Promise<void> => {
		const real = globalThis.fetch;
		const calls: string[] = [];
		globalThis.fetch = (input, init) => {
			const url = String(input instanceof Request ? input.url : input);
			if (!url.includes("knot.tangled.sh")) return real(input, init);
			calls.push(url);
			return Promise.resolve(answer.clone());
		};
		try {
			await play(calls);
		} finally {
			globalThis.fetch = real;
		}
	};
</script>

<Story name="Unread" args={{ notification: mention }}>
	{#snippet template(args)}
		<div class={frame}><NotificationItem {...args} /></div>
	{/snippet}
</Story>

<Story name="Read" args={{ notification: read(mention) }}>
	{#snippet template(args)}
		<div class={frame}><NotificationItem {...args} /></div>
	{/snippet}
</Story>

<Story name="Star" args={{ notification: starred }}>
	{#snippet template(args)}
		<div class={frame}><NotificationItem {...args} /></div>
	{/snippet}
</Story>

<Story name="Follow" args={{ notification: followed }}>
	{#snippet template(args)}
		<div class={frame}><NotificationItem {...args} /></div>
	{/snippet}
</Story>

<Story name="Merged pull" args={{ notification: merged }}>
	{#snippet template(args)}
		<div class={frame}><NotificationItem {...args} /></div>
	{/snippet}
</Story>

<Story
	name="Collaboration invite"
	args={{ notification: collaboratorInvite }}
	parameters={{ auth: true }}
>
	{#snippet template(args)}
		<div class={frame}><NotificationItem {...args} /></div>
	{/snippet}
</Story>

<Story name="Organization invite" args={{ notification: orgInvite }} parameters={{ auth: true }}>
	{#snippet template(args)}
		<div class={frame}><NotificationItem {...args} /></div>
	{/snippet}
</Story>

<Story
	name="Invite on a session minted before the scopes"
	args={{ notification: collaboratorInvite }}
	parameters={{ auth: { scope: "atproto repo:sh.tangled.knot" } }}
>
	{#snippet template(args)}
		<div class={frame}><NotificationItem {...args} /></div>
	{/snippet}
</Story>

<Story
	name="Invite with no session behind it"
	args={{ notification: collaboratorInvite }}
	parameters={{ auth: false }}
>
	{#snippet template(args)}
		<div class={frame}><NotificationItem {...args} /></div>
	{/snippet}
</Story>
<Story
	name="Accepted"
	args={{ notification: collaboratorInvite }}
	parameters={{ auth: { respond: acceptancePublished } }}
	play={async ({ canvasElement }) =>
		withKnot(new Response(null, { status: 200 }), async (calls) => {
			const canvas = within(canvasElement);
			await userEvent.click(canvas.getByRole("button", { name: "Accept" }));
			await waitFor(() => expect(canvas.getByText("Accepted")).toBeVisible());
			expect(calls).toEqual([
				"https://knot.tangled.sh/xrpc/sh.tangled.repo.acceptCollaboration"
			]);
		})}
>
	{#snippet template(args)}
		<div class={frame}><NotificationItem {...args} /></div>
	{/snippet}
</Story>

<Story
	name="Offer withdrawn mid-flight"
	args={{ notification: collaboratorInvite }}
	parameters={{ auth: { respond: acceptancePublished } }}
	play={async ({ canvasElement }) =>
		withKnot(
			new Response(JSON.stringify({ error: "Forbidden", message: withdrawn }), {
				status: 403,
				headers: { "content-type": "application/json" }
			}),
			async () => {
				const canvas = within(canvasElement);
				await userEvent.click(canvas.getByRole("button", { name: "Accept" }));
				await waitFor(() => expect(canvas.getByText(withdrawn)).toBeVisible());
				expect(canvas.getByRole("button", { name: "Try again" })).toBeVisible();
			}
		)}
>
	{#snippet template(args)}
		<div class={frame}><NotificationItem {...args} /></div>
	{/snippet}
</Story>

<Story name="Every type" parameters={{ auth: true }}>
	{#snippet template(args)}
		<div class={frame}>
			{#each notifications as notification (notification.uri)}
				<NotificationItem {notification} onToggleRead={args.onToggleRead} />
			{/each}
		</div>
	{/snippet}
</Story>
