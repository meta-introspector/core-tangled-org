<script module lang="ts">
	import { defineMeta, type StoryContext } from "@storybook/addon-svelte-csf";
	import { expect, screen, userEvent, waitFor } from "storybook/test";
	import StarButton from "$lib/components/repo/StarButton.svelte";
	import { holdErrorReset } from "$storybook/holdErrorReset";

	// the toggle (create/delete) goes through the mock agent's handler, so a story
	// that needs a successful toggle passes `respond` on the auth parameter.
	const respond = (pathname: string): Response => {
		if (pathname.includes("createRecord")) {
			return Response.json({
				uri: "at://did:plc:alice/org.tangled.feed.star/3lknew",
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
		subject: {
			kind: "repo" as const,
			did: "did:plc:repo",
			ownerHandle: "dawn",
			name: "tangled"
		},
		initialCount: 128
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

<Story
	name="Star failed"
	asChild
	play={failed("Star")}
	beforeEach={holdErrorReset}
	parameters={{ auth: true }}
>
	<StarButton {...args} initialRkey={null} />
</Story>

<Story
	name="Unstar failed"
	asChild
	play={failed("Starred")}
	beforeEach={holdErrorReset}
	parameters={{ auth: true }}
>
	<StarButton {...args} initialRkey="3jzstar" />
</Story>

<Story name="Error clears" asChild play={errorClears} parameters={{ auth: true }}>
	<StarButton {...args} initialRkey={null} />
</Story>

<Story name="Count hidden" asChild play={notStarred} parameters={{ auth: true }}>
	<StarButton {...args} initialRkey={null} hideCount={true} />
</Story>

<Story name="Signed out" asChild play={signedOutStars} parameters={{ auth: false }}>
	<StarButton {...args} initialRkey={null} />
</Story>
