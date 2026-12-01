<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import { expect, screen, userEvent, waitFor } from "storybook/test";
	import type { StarSubject } from "#lib/api/graph.ts";
	import StarButton from "#lib/components/repo/StarButton.svelte";
	import { holdErrorReset } from "#storybook/holdErrorReset.ts";
	import type { PlayContext } from "#storybook/play.ts";
	import { hang, recordWrite } from "#storybook/respond.ts";

	// the toggle (create/delete) goes through the mock agent's handler, so a story
	// that needs a successful toggle passes `respond` on the auth parameter.
	const respond = recordWrite("org.tangled.feed.star");

	const args = {
		subject: {
			kind: "repo",
			did: "did:plc:repo",
			ownerHandle: "bob",
			name: "tangled"
		} as StarSubject,
		initialCount: 128,
		initialRkey: null
	};

	const notStarred = async ({ canvas }: PlayContext) => {
		const button = await canvas.findByRole("button", { name: "Star" });
		await waitFor(() => expect(button).toBeEnabled());
	};

	const starred = async ({ canvas }: PlayContext) => {
		const button = await canvas.findByRole("button", { name: "Starred" });
		await waitFor(() => expect(button).toBeEnabled());
	};

	const starring = async ({ canvas }: PlayContext) => {
		const button = await canvas.findByRole("button", { name: "Star" });
		await userEvent.click(button);
		await waitFor(() => expect(canvas.getByRole("button", { name: "Starred" })).toBeVisible());
	};

	const starringLoading = async ({ canvas }: PlayContext) => {
		const button = await canvas.findByRole("button", { name: "Star" });
		await userEvent.click(button);
		await waitFor(() => expect(button).toHaveAccessibleName("Starred"));
		await expect(button).toHaveAttribute("aria-busy", "true");
	};

	const unstarring = async ({ canvas }: PlayContext) => {
		const button = await canvas.findByRole("button", { name: "Starred" });
		await userEvent.click(button);
		await waitFor(() => expect(canvas.getByRole("button", { name: "Star" })).toBeVisible());
	};

	const failed =
		(name: string) =>
		async ({ canvas }: PlayContext) => {
			const button = await canvas.findByRole("button", { name });
			await waitFor(() => expect(button).toBeEnabled());
			await userEvent.click(button);
			await waitFor(() =>
				expect(canvas.getByRole("button", { name })).toHaveAttribute(
					"data-variant",
					"danger"
				)
			);
			await userEvent.hover(canvas.getByRole("button", { name }));
			await waitFor(() =>
				expect(screen.getByRole("tooltip")).toHaveTextContent("Something went wrong")
			);
		};

	const errorClears = async (context: PlayContext) => {
		await failed("Star")(context);
		const { canvas } = context;
		await waitFor(
			() =>
				expect(canvas.getByRole("button", { name: "Star" })).not.toHaveAttribute(
					"data-variant",
					"danger"
				),
			{ timeout: 3000 }
		);
		await waitFor(() => expect(canvas.queryByRole("tooltip")).toBeNull());
	};

	const signedOutStars = async ({ canvas }: PlayContext) => {
		const [star] = await canvas.findAllByRole("link", { name: "Star" });
		expect(star.getAttribute("href")).toContain("/login");
	};

	const { Story } = defineMeta({
		title: "Repo/StarButton",
		component: StarButton,
		tags: ["autodocs"],
		args
	});
</script>

<Story name="Not starred" play={notStarred} parameters={{ auth: true }} />

<Story
	name="Starred"
	args={{ initialRkey: "3jzstar" }}
	play={starred}
	parameters={{ auth: true }}
/>

<Story name="Starring" play={starring} parameters={{ auth: { respond } }} />

<Story name="Starring (loading)" play={starringLoading} parameters={{ auth: { respond: hang } }} />

<Story
	name="Unstarring"
	args={{ initialRkey: "3jzstar" }}
	play={unstarring}
	parameters={{ auth: { respond } }}
/>

<Story
	name="Star failed"
	play={failed("Star")}
	beforeEach={holdErrorReset}
	parameters={{ auth: true }}
/>

<Story
	name="Unstar failed"
	args={{ initialRkey: "3jzstar" }}
	play={failed("Starred")}
	beforeEach={holdErrorReset}
	parameters={{ auth: true }}
/>

<Story name="Error clears" play={errorClears} parameters={{ auth: true }} />

<Story
	name="Count hidden"
	args={{ count: "never" }}
	play={notStarred}
	parameters={{ auth: true }}
/>

<Story name="Signed out" play={signedOutStars} parameters={{ auth: false }} />
