<script module lang="ts">
	import { defineMeta, type StoryContext } from "@storybook/addon-svelte-csf";
	import { expect, screen, userEvent, waitFor } from "storybook/test";
	import SubscribeButton from "./SubscribeButton.svelte";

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

	// the two labels are layered in one grid cell so the box never resizes, so the
	// button's text content always holds both words — assert on the accessible name,
	// which comes from the single sr-only label.
	const watchButton = (canvas: PlayContext["canvas"]) =>
		canvas.findByRole("button", { name: /^watch$/i });
	const unwatchButton = (canvas: PlayContext["canvas"]) =>
		canvas.findByRole("button", { name: /^unwatch$/i });

	// the initial read is still in flight: the button just reads "Watch" — there is no
	// loading state, and a click before the read lands is ignored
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

	// clicking watch: the icon swaps to a spinner while the request is in flight, then
	// the eye swaps to eye-off and the label crossfades to "Unwatch"
	const subscribing = async ({ canvas }: PlayContext) => {
		const button = await watchButton(canvas);
		await waitFor(() => expect(button).toBeEnabled());
		await userEvent.click(button);
		await waitFor(() =>
			expect(canvas.getByRole("button", { name: /^unwatch$/i })).toBeVisible()
		);
	};

	const unsubscribing = async ({ canvas }: PlayContext) => {
		const button = await unwatchButton(canvas);
		await waitFor(() => expect(button).toBeEnabled());
		await userEvent.click(button);
		await waitFor(() => expect(canvas.getByRole("button", { name: /^watch$/i })).toBeVisible());
	};

	// the subscription query failed: the button turns red with a triangle-alert icon,
	// and hovering shows the error message in a tooltip. the error state clears itself
	// after 2s, dropping the button back to its normal default state.
	const loadError = async ({ canvas }: PlayContext) => {
		await waitFor(() =>
			expect(canvas.getByRole("button", { name: /^watch$/i })).toHaveAttribute(
				"data-variant",
				"danger"
			)
		);
		await userEvent.hover(canvas.getByRole("button", { name: /^watch$/i }));
		await waitFor(() =>
			expect(screen.getByRole("tooltip")).toHaveTextContent(
				"Could not load subscription state"
			)
		);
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

	// the toggle request failed: the button falls into the same red error state, then
	// clears back to normal after 2s
	const toggleError = async ({ canvas }: PlayContext) => {
		const button = await watchButton(canvas);
		await waitFor(() => expect(button).toBeEnabled());
		await userEvent.click(button);
		await waitFor(() => expect(button).toHaveAttribute("data-variant", "danger"));
		await waitFor(() => expect(button).not.toHaveAttribute("data-variant", "danger"), {
			timeout: 3000
		});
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

<Story name="Load error" asChild play={loadError} parameters={{ auth: true, fetchMode: "error" }}>
	<SubscribeButton repoDid="did:plc:repo" />
</Story>

<Story
	name="Toggle error"
	asChild
	play={toggleError}
	parameters={{ auth: true, fetchMode: "not-subscribed" }}
>
	<SubscribeButton repoDid="did:plc:repo" />
</Story>

<Story name="Signed out" asChild parameters={{ auth: false }}>
	<SubscribeButton repoDid="did:plc:repo" />
</Story>
