<script module lang="ts">
	import { defineMeta, type StoryContext } from "@storybook/addon-svelte-csf";
	import { expect, screen, userEvent, waitFor } from "storybook/test";
	import StarButton from "./StarButton.svelte";

	// the toggle (create/delete) goes through the mock agent's handler, so a story
	// that needs a successful toggle passes `respond` on the auth parameter.
	const respond = (pathname: string): Response => {
		if (pathname.includes("createRecord")) {
			return Response.json({
				uri: "at://did:plc:alice/sh.tangled.feed.star/3lknew",
				cid: "bafyreibfko5xzzdptcimcaql4tmsaffgr6jhreyjz3tv6nlh34si6k4u7e"
			});
		}
		if (pathname.includes("deleteRecord")) {
			return Response.json({});
		}
		return new Response(null, { status: 404 });
	};

	// a never-settling respond keeps the toggle in its loading state so the
	// spinner swap can be asserted
	const hang = () => new Promise<Response>(() => {});

	type PlayContext = Pick<StoryContext<Record<string, unknown>>, "canvas">;

	const args = {
		repoDid: "did:plc:repo",
		repoOwnerHandle: "dawn",
		repoName: "tangled",
		initialCount: 128
	};

	const notStarred = async ({ canvas }: PlayContext) => {
		const button = await canvas.findByRole("button", { name: "Star" });
		await waitFor(() => expect(button).toBeEnabled());
	};

	const starred = async ({ canvas }: PlayContext) => {
		const button = await canvas.findByRole("button", { name: "Unstar" });
		await waitFor(() => expect(button).toBeEnabled());
	};

	// clicking star: the icon swaps to a spinner while the write is in flight, then the
	// star swaps to star-off and the label crossfades to "Unstar"
	const starring = async ({ canvas }: PlayContext) => {
		const button = await canvas.findByRole("button", { name: "Star" });
		await userEvent.click(button);
		await waitFor(() => expect(canvas.getByRole("button", { name: "Unstar" })).toBeVisible());
	};

	// a hung write: the button commits to "Unstar" straight away and stays there while the
	// write is still out, with only aria-busy reporting that it has not settled
	const starringLoading = async ({ canvas }: PlayContext) => {
		const button = await canvas.findByRole("button", { name: "Star" });
		await userEvent.click(button);
		await waitFor(() => expect(button).toHaveAccessibleName("Unstar"));
		await expect(button).toHaveAttribute("aria-busy", "true");
	};

	const unstarring = async ({ canvas }: PlayContext) => {
		const button = await canvas.findByRole("button", { name: "Unstar" });
		await userEvent.click(button);
		await waitFor(() => expect(canvas.getByRole("button", { name: "Star" })).toBeVisible());
	};

	// the toggle failed: the button turns red with a triangle-alert icon, and
	// hovering shows the error in a tooltip. the error clears itself after 2s.
	const toggleError = async ({ canvas }: PlayContext) => {
		const button = await canvas.findByRole("button", { name: "Star" });
		await waitFor(() => expect(button).toBeEnabled());
		await userEvent.click(button);
		await waitFor(() =>
			expect(canvas.getByRole("button", { name: "Star" })).toHaveAttribute(
				"data-variant",
				"danger"
			)
		);
		await userEvent.hover(button);
		await waitFor(() =>
			expect(screen.getByRole("tooltip")).toHaveTextContent("Something went wrong")
		);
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

<Story name="Not starred" asChild play={notStarred} parameters={{ auth: true }}>
	<StarButton {...args} initialRkey={null} />
</Story>

<Story name="Starred" asChild play={starred} parameters={{ auth: true }}>
	<StarButton {...args} initialRkey="3jzstar" />
</Story>

<Story name="Starring" asChild play={starring} parameters={{ auth: { respond } }}>
	<StarButton {...args} initialRkey={null} />
</Story>

<Story
	name="Starring (loading)"
	asChild
	play={starringLoading}
	parameters={{ auth: { respond: hang } }}
>
	<StarButton {...args} initialRkey={null} />
</Story>

<Story name="Unstarring" asChild play={unstarring} parameters={{ auth: { respond } }}>
	<StarButton {...args} initialRkey="3jzstar" />
</Story>

<Story name="Toggle error" asChild play={toggleError} parameters={{ auth: true }}>
	<StarButton {...args} initialRkey={null} />
</Story>

<Story name="Signed out" asChild play={signedOutStars} parameters={{ auth: false }}>
	<StarButton {...args} initialRkey={null} />
</Story>
