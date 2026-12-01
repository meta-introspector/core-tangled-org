<script module lang="ts">
	import { defineMeta, type StoryContext } from "@storybook/addon-svelte-csf";
	import { expect, userEvent, waitFor } from "storybook/test";
	import RepoCard from "#lib/components/repo/RepoCard.svelte";
	import type { RepoCardData } from "#lib/components/profile/types.ts";

	const repo: RepoCardData = {
		name: "core",
		repoDid: "did:plc:3p7ejjxnufohsygt5vbyxb2i",
		ownerHandle: "tangled.org",
		description: "The knot server, appview, and everything that makes tangled tick.",
		createdAt: "2025-06-01T10:30:00Z",
		private: false,
		language: "Go",
		stars: 42,
		forks: 7,
		issues: 3,
		pulls: 5,
		viewerStarRkey: null
	};

	// the write never settles, so the count shown is the optimistic one
	const hang = () => new Promise<Response>(() => {});

	const optimisticStar = async ({
		canvas
	}: Pick<StoryContext<Record<string, unknown>>, "canvas">) => {
		const button = await canvas.findByRole("button", { name: "Star" });
		await waitFor(() => expect(button).toBeEnabled());
		await expect(canvas.getByText("42")).toBeVisible();
		await userEvent.click(button);
		await waitFor(() => expect(canvas.getByText("43")).toBeVisible());
	};

	const offersNoStar = async ({
		canvas
	}: Pick<StoryContext<Record<string, unknown>>, "canvas">) => {
		await canvas.findByText(`${repo.ownerHandle}/${repo.name}`);
		await expect(canvas.queryByRole("button", { name: "Star" })).toBeNull();
	};

	const marksPrivate = async ({
		canvas
	}: Pick<StoryContext<Record<string, unknown>>, "canvas">) => {
		await expect(await canvas.findByText("Private repository")).toBeInTheDocument();
	};

	const marksNothing = async ({
		canvas
	}: Pick<StoryContext<Record<string, unknown>>, "canvas">) => {
		await canvas.findByText(`${repo.ownerHandle}/${repo.name}`);
		await expect(canvas.queryByText("Private repository")).toBeNull();
	};

	const { Story } = defineMeta({
		title: "Repo/RepoCard",
		component: RepoCard,
		tags: ["autodocs"],
		argTypes: {
			starButton: { control: "boolean" },
			showOwner: { control: "boolean" },
			uniformHeight: { control: "boolean" },
			border: { control: "boolean" },
			background: { control: "boolean" }
		},
		args: {
			repo,
			starButton: false,
			showOwner: true,
			border: true,
			background: true
		}
	});
</script>

<Story name="Default" play={marksNothing} />
<Story name="Private" args={{ repo: { ...repo, private: true } }} play={marksPrivate} />
<Story name="No owner" args={{ showOwner: false }} />
<Story name="Plain (timeline)" args={{ border: false, background: false }} />

<!-- the repos and starred tab skeletons are captured from this, so it gets a grid cell's width -->
<Story
	name="With star button"
	parameters={{ auth: true, bones: { class: "w-full md:w-[calc(50%-7px)] lg:w-122" } }}
>
	{#snippet template(args)}
		<RepoCard {...args} starButton uniformHeight />
	{/snippet}
</Story>

<Story
	name="Private, with star button"
	args={{ repo: { ...repo, private: true } }}
	parameters={{ auth: true }}
	play={offersNoStar}
>
	{#snippet template(args)}
		<RepoCard {...args} starButton />
	{/snippet}
</Story>

<Story name="Optimistic star count" play={optimisticStar} parameters={{ auth: { respond: hang } }}>
	{#snippet template(args)}
		<RepoCard {...args} starButton />
	{/snippet}
</Story>

<!-- the pin editor sizes its tiles with an invisible card that has no owner yet -->
<Story
	name="Without owner"
	args={{ repo: { ...repo, ownerHandle: "" }, links: false, showOwner: false }}
	play={async ({ canvas }) => {
		await expect(canvas.getByText("core")).toBeVisible();
		await expect(canvas.queryByRole("link")).toBeNull();
	}}
/>

<!-- popular repo: every stat abbreviates -->
<Story
	name="Large counts"
	args={{ repo: { ...repo, stars: 128_400, forks: 9_870, issues: 1_020, pulls: 2_500_000 } }}
/>

<!-- a fresh repo has nothing to count, so the card is just its name -->
<Story
	name="Fresh repo"
	args={{
		repo: {
			...repo,
			description: undefined,
			language: undefined,
			stars: 0,
			forks: 0,
			issues: 0,
			pulls: 0
		}
	}}
/>
