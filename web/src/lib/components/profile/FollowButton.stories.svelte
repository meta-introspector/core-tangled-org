<script module lang="ts">
	import { defineMeta, type StoryContext } from "@storybook/addon-svelte-csf";
	import { expect, screen, userEvent, waitFor } from "storybook/test";
	import FollowButton from "#lib/components/profile/FollowButton.svelte";
	import { holdErrorReset } from "#storybook/holdErrorReset.ts";

	// the toggle (put/delete) goes through the mock agent's handler, so a story
	// that needs a successful toggle passes `respond` on the auth parameter.
	const respond = (pathname: string): Response => {
		if (pathname.includes("putRecord")) {
			return Response.json({
				uri: "at://did:plc:alice/org.tangled.graph.follow/did:plc:subject",
				cid: "bafyreibfko5xzzdptcimcaql4tmsaffgr6jhreyjz3tv6nlh34si6k4u7e"
			});
		}
		if (pathname.includes("deleteRecord")) {
			return Response.json({});
		}
		return new Response(null, { status: 404 });
	};

	// a never-settling respond keeps the toggle in its loading state so the
	// busy state can be asserted
	const hang = () => new Promise<Response>(() => {});

	type PlayContext = Pick<StoryContext<Record<string, unknown>>, "canvas">;

	const subject = "did:plc:subject";

	const notFollowing = async ({ canvas }: PlayContext) => {
		const button = await canvas.findByRole("button", { name: "Follow" });
		await waitFor(() => expect(button).toBeEnabled());
	};

	const following = async ({ canvas }: PlayContext) => {
		const button = await canvas.findByRole("button", { name: "Unfollow" });
		await waitFor(() => expect(button).toBeEnabled());
	};

	// clicking follow: the button goes busy while the write is in flight, then
	// settles on "Unfollow" with the minus icon
	const followingNow = async ({ canvas }: PlayContext) => {
		const button = await canvas.findByRole("button", { name: "Follow" });
		await userEvent.click(button);
		await waitFor(() => expect(canvas.getByRole("button", { name: "Unfollow" })).toBeVisible());
	};

	// a hung write: the button stays on "Follow", disabled and marked busy
	const followingLoading = async ({ canvas }: PlayContext) => {
		const button = await canvas.findByRole("button", { name: "Follow" });
		await userEvent.click(button);
		await waitFor(() => expect(button).toHaveAttribute("aria-busy", "true"));
		await expect(button).toHaveTextContent("Follow");
		await expect(button).toBeDisabled();
	};

	const unfollowing = async ({ canvas }: PlayContext) => {
		const button = await canvas.findByRole("button", { name: "Unfollow" });
		await userEvent.click(button);
		await waitFor(() => expect(canvas.getByRole("button", { name: "Follow" })).toBeVisible());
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
		await failed("Follow")(context);
		const { canvas } = context;
		await waitFor(
			() =>
				expect(canvas.getByRole("button", { name: "Follow" })).not.toHaveAttribute(
					"data-variant",
					"danger"
				),
			{ timeout: 3000 }
		);
		await waitFor(() => expect(canvas.queryByRole("tooltip")).toBeNull());
	};

	const signedOutFollow = async ({ canvas }: PlayContext) => {
		const [follow] = await canvas.findAllByRole("link", { name: "Follow" });
		expect(follow.getAttribute("href")).toContain("/login");
	};

	const { Story } = defineMeta({
		title: "Profile/FollowButton",
		component: FollowButton,
		tags: ["autodocs"],
		args: { profileDid: subject }
	});
</script>

<Story name="Not following" asChild play={notFollowing} parameters={{ auth: true }}>
	<div class="w-48">
		<FollowButton profileDid={subject} initialRkey={null} />
	</div>
</Story>

<Story name="Following" asChild play={following} parameters={{ auth: true }}>
	<div class="w-48">
		<FollowButton profileDid={subject} initialRkey="3jkfollow" />
	</div>
</Story>

<Story name="Following now" asChild play={followingNow} parameters={{ auth: { respond } }}>
	<div class="w-48">
		<FollowButton profileDid={subject} initialRkey={null} />
	</div>
</Story>

<Story
	name="Following (loading)"
	asChild
	play={followingLoading}
	parameters={{ auth: { respond: hang } }}
>
	<div class="w-48">
		<FollowButton profileDid={subject} initialRkey={null} />
	</div>
</Story>

<Story name="Unfollowing" asChild play={unfollowing} parameters={{ auth: { respond } }}>
	<div class="w-48">
		<FollowButton profileDid={subject} initialRkey="3jkfollow" />
	</div>
</Story>

<Story
	name="Follow failed"
	asChild
	play={failed("Follow")}
	beforeEach={holdErrorReset}
	parameters={{ auth: true }}
>
	<div class="w-48">
		<FollowButton profileDid={subject} initialRkey={null} />
	</div>
</Story>

<Story
	name="Unfollow failed"
	asChild
	play={failed("Unfollow")}
	beforeEach={holdErrorReset}
	parameters={{ auth: true }}
>
	<div class="w-48">
		<FollowButton profileDid={subject} initialRkey="3jkfollow" />
	</div>
</Story>

<Story name="Error clears" asChild play={errorClears} parameters={{ auth: true }}>
	<div class="w-48">
		<FollowButton profileDid={subject} initialRkey={null} />
	</div>
</Story>

<Story name="Signed out" asChild play={signedOutFollow} parameters={{ auth: false }}>
	<div class="w-48">
		<FollowButton profileDid={subject} initialRkey={null} />
	</div>
</Story>
