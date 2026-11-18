<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import { expect, screen, userEvent, waitFor } from "storybook/test";
	import type { Public } from "#lib/api/public.ts";
	import SubscribeButton from "#lib/components/repo/SubscribeButton.svelte";
	import { holdErrorReset } from "#storybook/holdErrorReset.ts";
	import type { PlayContext } from "#storybook/play.ts";
	import { recordWrite } from "#storybook/respond.ts";

	const BOBBIN_URL = "https://bobbin.example.test";
	const SUB_RKEY = "3lksub";
	const pending = new Promise<string | null>(() => {});

	// the toggle (create/delete) goes through the mock agent's handler instead, so a
	// story that needs a successful toggle passes `respond` on the auth parameter.
	const respond = recordWrite("org.tangled.feed.subscription");

	const watchButton = (canvas: PlayContext["canvas"]) =>
		canvas.findByRole("button", { name: /^watch$/i });
	const unwatchButton = (canvas: PlayContext["canvas"]) =>
		canvas.findByRole("button", { name: /^watching$/i });

	const loadingState = async ({ canvas }: PlayContext) => {
		await expect(await watchButton(canvas)).toBeDisabled();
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
		args: { repo: { did: "did:plc:repo" } as Public<{ did: string }>, initialRkey: null },
		parameters: {
			sveltekit_experimental: {
				state: { page: { data: { publicConfig: { bobbinUrl: BOBBIN_URL } } } }
			}
		}
	});
</script>

<Story
	name="Loading"
	args={{ initialRkey: pending }}
	play={loadingState}
	parameters={{ auth: true }}
/>

<Story name="Not watching" play={notWatching} parameters={{ auth: true }} />

<Story
	name="Watching"
	args={{ initialRkey: SUB_RKEY }}
	play={watching}
	parameters={{ auth: true }}
/>

<Story name="Subscribing" play={subscribing} parameters={{ auth: { respond } }} />

<Story
	name="Unsubscribing"
	args={{ initialRkey: SUB_RKEY }}
	play={unsubscribing}
	parameters={{ auth: { respond } }}
/>

<Story
	name="Watch failed"
	play={toggleFailed(/^watch$/i)}
	beforeEach={holdErrorReset}
	parameters={{ auth: true }}
/>

<Story
	name="Unwatch failed"
	args={{ initialRkey: SUB_RKEY }}
	play={toggleFailed(/^watching$/i)}
	beforeEach={holdErrorReset}
	parameters={{ auth: true }}
/>

<Story name="Error clears" play={errorClears} parameters={{ auth: true }} />

<Story name="Signed out" parameters={{ auth: false }} />
