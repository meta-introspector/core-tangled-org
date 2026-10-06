<script module lang="ts">
	import { defineMeta, type StoryContext } from "@storybook/addon-svelte-csf";
	import { expect, screen, userEvent, waitFor } from "storybook/test";
	import SubscribeButton from "$lib/components/repo/SubscribeButton.svelte";
	import { holdErrorReset } from "$storybook/holdErrorReset";

	const BOBBIN_URL = "https://bobbin.example.test";
	const GET_SUB = "org.tangled.feed.subscription.getForActor";
	const SUB_URI = "at://did:plc:alice/org.tangled.feed.subscription/3lksub";

	type FetchMode = "loading" | "not-subscribed" | "subscribed" | "error";

	// the initial subscription check goes through window.fetch (via createBobbinClient),
	// so each story swaps in a fetch mock that answers the getForActor query differently.
	const mockFetch = (mode: FetchMode): typeof fetch => {
		if (mode === "loading") {
			return (() => new Promise<Response>(() => {})) as typeof fetch;
		}
		return (async (input: RequestInfo | URL) => {
			const url = String(input instanceof Request ? input.url : input);
			if (!url.includes(GET_SUB)) return new Response(null, { status: 404 });
			switch (mode) {
				case "not-subscribed":
					return new Response(null, { status: 404 });
				case "subscribed":
					return Response.json({ uri: SUB_URI });
				case "error":
					return Response.json(
						{ error: "InternalError", message: "bobbin is down" },
						{ status: 500 }
					);
			}
		}) as typeof fetch;
	};

	const installFetchMock = ({ parameters }: { parameters: Record<string, unknown> }) => {
		const mode = (parameters.fetchMode as FetchMode) ?? "not-subscribed";
		const original = window.fetch;
		window.fetch = mockFetch(mode);
		return () => {
			window.fetch = original;
		};
	};

	// the toggle (create/delete) goes through the mock agent's handler instead, so a
	// story that needs a successful toggle passes `respond` on the auth parameter.
	const respond = (pathname: string): Response => {
		if (pathname.includes("createRecord")) {
			return Response.json({
				uri: "at://did:plc:alice/org.tangled.feed.subscription/3lknew",
				cid: "bafyreibfko5xzzdptcimcaql4tmsaffgr6jhreyjz3tv6nlh34si6k4u7e"
			});
		}
		if (pathname.includes("deleteRecord")) {
			return Response.json({});
		}
		return new Response(null, { status: 404 });
	};

	type PlayContext = Pick<StoryContext<Record<string, unknown>>, "canvas">;

	const watchButton = (canvas: PlayContext["canvas"]) =>
		canvas.findByRole("button", { name: /^watch$/i });
	const unwatchButton = (canvas: PlayContext["canvas"]) =>
		canvas.findByRole("button", { name: /^watching$/i });

	const loadingState = async ({ canvas }: PlayContext) => {
		await expect(await watchButton(canvas)).toBeVisible();
	};

	const notWatching = async ({ canvas }: PlayContext) => {
		const button = await watchButton(canvas);
		await waitFor(() => expect(button).toBeEnabled());
	};

	const watching = async ({ canvas }: PlayContext) => {
		const button = await unwatchButton(canvas);
		await waitFor(() => expect(button).toBeEnabled());
	};

	const subscribing = async ({ canvas }: PlayContext) => {
		const button = await watchButton(canvas);
		await waitFor(() => expect(button).toBeEnabled());
		await userEvent.click(button);
		await waitFor(() =>
			expect(canvas.getByRole("button", { name: /^watching$/i })).toBeVisible()
		);
	};

	const unsubscribing = async ({ canvas }: PlayContext) => {
		const button = await unwatchButton(canvas);
		await waitFor(() => expect(button).toBeEnabled());
		await userEvent.click(button);
		await waitFor(() => expect(canvas.getByRole("button", { name: /^watch$/i })).toBeVisible());
	};

	const showsError = async (canvas: PlayContext["canvas"], name: RegExp, message: string) => {
		await waitFor(() =>
			expect(canvas.getByRole("button", { name })).toHaveAttribute("data-variant", "danger")
		);
		await userEvent.hover(canvas.getByRole("button", { name }));
		await waitFor(() => expect(screen.getByRole("tooltip")).toHaveTextContent(message));
	};

	const loadFailed = async ({ canvas }: PlayContext) => {
		await showsError(canvas, /^watch$/i, "Could not load subscription state");
	};

	const toggleFailed =
		(name: RegExp) =>
		async ({ canvas }: PlayContext) => {
			const button = await canvas.findByRole("button", { name });
			await waitFor(() => expect(button).toBeEnabled());
			await userEvent.click(button);
			await showsError(canvas, name, "Failed to update subscription");
		};

	const errorClears = async (context: PlayContext) => {
		await toggleFailed(/^watch$/i)(context);
		const { canvas } = context;
		await waitFor(
			() =>
				expect(canvas.getByRole("button", { name: /^watch$/i })).not.toHaveAttribute(
					"data-variant",
					"danger"
				),
			{ timeout: 3000 }
		);
		await waitFor(() => expect(canvas.queryByRole("tooltip")).toBeNull());
	};

	const { Story } = defineMeta({
		title: "Repo/SubscribeButton",
		component: SubscribeButton,
		tags: ["autodocs"],
		parameters: {
			sveltekit_experimental: {
				state: { page: { data: { publicConfig: { bobbinUrl: BOBBIN_URL } } } }
			}
		},
		beforeEach: installFetchMock
	});
</script>

<Story name="Loading" asChild play={loadingState} parameters={{ auth: true, fetchMode: "loading" }}>
	<SubscribeButton repoDid="did:plc:repo" />
</Story>

<Story
	name="Not watching"
	asChild
	play={notWatching}
	parameters={{ auth: true, fetchMode: "not-subscribed" }}
>
	<SubscribeButton repoDid="did:plc:repo" />
</Story>

<Story name="Watching" asChild play={watching} parameters={{ auth: true, fetchMode: "subscribed" }}>
	<SubscribeButton repoDid="did:plc:repo" />
</Story>

<Story
	name="Subscribing"
	asChild
	play={subscribing}
	parameters={{ auth: { respond }, fetchMode: "not-subscribed" }}
>
	<SubscribeButton repoDid="did:plc:repo" />
</Story>

<Story
	name="Unsubscribing"
	asChild
	play={unsubscribing}
	parameters={{ auth: { respond }, fetchMode: "subscribed" }}
>
	<SubscribeButton repoDid="did:plc:repo" />
</Story>

<Story
	name="Load failed"
	asChild
	play={loadFailed}
	beforeEach={holdErrorReset}
	parameters={{ auth: true, fetchMode: "error" }}
>
	<SubscribeButton repoDid="did:plc:repo" />
</Story>

<Story
	name="Watch failed"
	asChild
	play={toggleFailed(/^watch$/i)}
	beforeEach={holdErrorReset}
	parameters={{ auth: true, fetchMode: "not-subscribed" }}
>
	<SubscribeButton repoDid="did:plc:repo" />
</Story>

<Story
	name="Unwatch failed"
	asChild
	play={toggleFailed(/^watching$/i)}
	beforeEach={holdErrorReset}
	parameters={{ auth: true, fetchMode: "subscribed" }}
>
	<SubscribeButton repoDid="did:plc:repo" />
</Story>

<Story
	name="Error clears"
	asChild
	play={errorClears}
	parameters={{ auth: true, fetchMode: "not-subscribed" }}
>
	<SubscribeButton repoDid="did:plc:repo" />
</Story>

<Story name="Signed out" asChild parameters={{ auth: false }}>
	<SubscribeButton repoDid="did:plc:repo" />
</Story>
