<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import { expect, screen, userEvent, waitFor } from "storybook/test";
	import type { Public } from "#lib/api/public.ts";
	import EntitySubscribeButton from "#lib/components/repo/EntitySubscribeButton.svelte";
	import { holdErrorReset } from "#storybook/holdErrorReset.ts";
	import { installFetch } from "#storybook/installFetch.ts";
	import type { PlayContext } from "#storybook/play.ts";
	import { hang, recordWrite } from "#storybook/respond.ts";

	const BOBBIN_URL = "https://bobbin.example.test";
	const GET_SUB = "org.tangled.feed.subscription.getForActor";
	const SUB_URI = "at://did:plc:alice/org.tangled.feed.subscription/3lksub";
	const ENTITY = "at://did:web:knot.test:repo/org.tangled.track.ticket/3labc";

	type FetchMode = "loading" | "not-subscribed" | "subscribed" | "muted" | "error";

	// the subscription lookup goes through window.fetch (via createBobbinClient), so each
	// story swaps in a fetch mock that answers getForActor differently. subscribing looks
	// again before it writes, and that lookup lands here too.
	const installSubscriptionFetch = ({ parameters }: { parameters: Record<string, unknown> }) => {
		const mode = (parameters.fetchMode as FetchMode) ?? "not-subscribed";
		return installFetch((url) => {
			if (mode === "loading") return hang();
			if (!url.pathname.includes(GET_SUB)) return new Response(null, { status: 404 });
			switch (mode) {
				case "not-subscribed":
					return new Response(null, { status: 404 });
				case "subscribed":
					return Response.json({ uri: SUB_URI, ignore: false });
				case "muted":
					return Response.json({ uri: SUB_URI, ignore: true });
				case "error":
					return Response.json(
						{ error: "InternalError", message: "bobbin is down" },
						{ status: 500 }
					);
			}
		});
	};

	const writeSubscription = recordWrite("org.tangled.feed.subscription");

	const respond = (pathname: string): Response =>
		pathname.includes("putRecord")
			? Response.json({
					uri: SUB_URI,
					cid: "bafyreibfko5xzzdptcimcaql4tmsaffgr6jhreyjz3tv6nlh34si6k4u7e"
				})
			: writeSubscription(pathname);

	const subscribeButton = (canvas: PlayContext["canvas"]) =>
		canvas.findByRole("button", { name: /^subscribe$/i });
	const unsubscribeButton = (canvas: PlayContext["canvas"]) =>
		canvas.findByRole("button", { name: /^unsubscribe$/i });

	const notSubscribed = async ({ canvas }: PlayContext) => {
		const button = await subscribeButton(canvas);
		await waitFor(() => expect(button).toBeEnabled());
	};

	const subscribed = async ({ canvas }: PlayContext) => {
		const button = await unsubscribeButton(canvas);
		await waitFor(() => expect(button).toBeEnabled());
	};

	const subscribing = async ({ canvas }: PlayContext) => {
		const button = await subscribeButton(canvas);
		await waitFor(() => expect(button).toBeEnabled());
		await userEvent.click(button);
		await waitFor(() =>
			expect(canvas.getByRole("button", { name: /^unsubscribe$/i })).toBeVisible()
		);
	};

	const unsubscribing = async ({ canvas }: PlayContext) => {
		const button = await unsubscribeButton(canvas);
		await waitFor(() => expect(button).toBeEnabled());
		await userEvent.click(button);
		await waitFor(() =>
			expect(canvas.getByRole("button", { name: /^subscribe$/i })).toBeVisible()
		);
	};

	const showsError = async (canvas: PlayContext["canvas"], name: RegExp, message: string) => {
		await waitFor(() =>
			expect(canvas.getByRole("button", { name })).toHaveAttribute("data-variant", "danger")
		);
		await userEvent.hover(canvas.getByRole("button", { name }));
		await waitFor(() => expect(screen.getByRole("tooltip")).toHaveTextContent(message));
	};

	const loadFailed = async ({ canvas }: PlayContext) => {
		await showsError(canvas, /^subscribe$/i, "Could not load subscription state");
	};

	// the write fails, so the faces flip back and the button turns to the warning face
	const toggleFailed =
		(name: RegExp) =>
		async ({ canvas }: PlayContext) => {
			const button = await canvas.findByRole("button", { name });
			await waitFor(() => expect(button).toBeEnabled());
			await userEvent.click(button);
			await showsError(canvas, name, "Failed to update subscription");
		};

	const { Story } = defineMeta({
		title: "Repo/EntitySubscribeButton",
		component: EntitySubscribeButton,
		tags: ["autodocs"],
		args: { entity: { uri: ENTITY } as Public<{ uri: string }>, bobbinUrl: BOBBIN_URL },
		beforeEach: installSubscriptionFetch
	});
</script>

<Story name="Loading" parameters={{ auth: true, fetchMode: "loading" }} />

<Story
	name="Not subscribed"
	play={notSubscribed}
	parameters={{ auth: true, fetchMode: "not-subscribed" }}
/>

<Story name="Subscribed" play={subscribed} parameters={{ auth: true, fetchMode: "subscribed" }} />

<Story name="Muted" play={notSubscribed} parameters={{ auth: true, fetchMode: "muted" }} />

<Story
	name="Notified by default"
	play={subscribed}
	args={{ notifiedByDefault: true }}
	parameters={{ auth: true, fetchMode: "not-subscribed" }}
/>

<Story
	name="Subscribing"
	play={subscribing}
	parameters={{ auth: { respond }, fetchMode: "not-subscribed" }}
/>

<Story
	name="Unsubscribing"
	play={unsubscribing}
	parameters={{ auth: { respond }, fetchMode: "subscribed" }}
/>

<Story name="Unmuting" play={subscribing} parameters={{ auth: { respond }, fetchMode: "muted" }} />

<Story
	name="Muting by default"
	play={unsubscribing}
	args={{ notifiedByDefault: true }}
	parameters={{ auth: { respond }, fetchMode: "not-subscribed" }}
/>

<Story
	name="Load failed"
	play={loadFailed}
	beforeEach={holdErrorReset}
	parameters={{ auth: true, fetchMode: "error" }}
/>

<Story
	name="Subscribe failed"
	play={toggleFailed(/^subscribe$/i)}
	beforeEach={holdErrorReset}
	parameters={{ auth: true, fetchMode: "not-subscribed" }}
/>

<Story
	name="Unsubscribe failed"
	play={toggleFailed(/^unsubscribe$/i)}
	beforeEach={holdErrorReset}
	parameters={{ auth: true, fetchMode: "subscribed" }}
/>

<Story name="Signed out" parameters={{ auth: false }} />
