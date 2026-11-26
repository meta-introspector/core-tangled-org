<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import { expect, userEvent, waitFor } from "storybook/test";
	import PullReviewCommentForm, {
		type CodeReference
	} from "#lib/components/repo/pulls/PullReviewCommentForm.svelte";

	const { Story } = defineMeta({
		title: "Repo/Pulls/PullReviewCommentForm",
		component: PullReviewCommentForm,
		tags: ["autodocs"],
		args: {
			currentCommit: "9a925efef6a0e6dfcd2d4317b4a1eee8752928b8",
			markup: { repo: "tangled.org/core", ref: "main", host: "tangled.org" },
			onsubmit: () => {}
		}
	});

	const oneReference: CodeReference[] = [
		{ key: "caddyfile", path: "Caddyfile", lines: { start: 64, end: 66 } }
	];

	const manyReferences: CodeReference[] = [
		{ key: "caddyfile", path: "Caddyfile", lines: { start: 64, end: 66 } },
		{ key: "repo", path: "repo.rs", lines: { start: 515 } },
		{ key: "lib", path: "lib.rs", lines: { start: 15 } }
	];

	const grownDraft = [
		"looks good to me!",
		"although i think one thing that should change is the workflow,",
		"ask claude to clean it up or something"
	].join("\n");

	const referencingDraft = [
		"Caddyfile[64:66] wrong port here",
		"please pull the string from the localization function for repo.rs[515]",
		"do not skip rustfmt in lib.rs[15]"
	].join("\n");
</script>

<script lang="ts">
	let submitted = $state<string[]>([]);
	let references = $state<CodeReference[]>(manyReferences);
</script>

<Story name="Resting" args={{ allowPinToCommit: false }}>
	{#snippet template(args)}
		<div class="w-75 space-y-xs bg-background-default p-md">
			<PullReviewCommentForm
				{...args}
				onsubmit={(body, _, commit) => {
					submitted.push(commit ? `${body} @${commit.slice(0, 8)}` : body);
				}}
			/>
			<output class="block space-y-2xs">
				{#each submitted as body, i (i)}
					<p>{body}</p>
				{/each}
			</output>
		</div>
	{/snippet}
</Story>

<Story
	name="Preview before replying"
	args={{ allowPinToCommit: false }}
	play={async ({ canvas }) => {
		const textarea = canvas.getByTestId("reviewComment");
		await userEvent.type(textarea, "**looks good**");
		const toggle = canvas.getByRole("button", { name: "Preview" });
		await expect(toggle).toBeEnabled();
		await userEvent.click(toggle);
		await waitFor(() =>
			expect(canvas.getByText("looks good", { selector: "strong" })).toBeVisible()
		);
		await expect(textarea).not.toBeVisible();
		await userEvent.click(canvas.getByRole("button", { name: "Comment" }));
		await waitFor(() => expect(textarea).toHaveValue(""));
		await expect(toggle).toHaveAttribute("aria-pressed", "false");
		await expect(textarea).toBeVisible();
	}}
>
	{#snippet template(args)}
		<div class="w-100 bg-background-default p-md">
			<PullReviewCommentForm {...args} />
		</div>
	{/snippet}
</Story>

<Story
	name="Commit pinned"
	args={{
		pinToCommit: true,
		value: "This port should come from the config"
	}}
>
	{#snippet template(args)}
		<div class="w-75 bg-background-default p-md">
			<PullReviewCommentForm {...args} />
		</div>
	{/snippet}
</Story>

<Story name="One code reference" args={{ references: oneReference }}>
	{#snippet template(args)}
		<div class="w-85 bg-background-default p-md">
			<PullReviewCommentForm {...args} onremovereference={() => {}} />
		</div>
	{/snippet}
</Story>

<Story name="Grown draft" args={{ allowPinToCommit: false, value: grownDraft }}>
	{#snippet template(args)}
		<div class="w-75 bg-background-default p-md">
			<PullReviewCommentForm {...args} />
		</div>
	{/snippet}
</Story>

<Story name="Many code references" args={{ value: referencingDraft }}>
	{#snippet template(args)}
		<div class="w-85 bg-background-default p-md">
			<PullReviewCommentForm
				{...args}
				{references}
				onremovereference={(reference) => {
					references = references.filter((r) => r.key !== reference.key);
				}}
			/>
		</div>
	{/snippet}
</Story>

<Story name="Failing">
	{#snippet template(args)}
		<div class="w-75 bg-background-default p-md">
			<PullReviewCommentForm
				{...args}
				onsubmit={() => {
					throw new Error("nope");
				}}
			/>
		</div>
	{/snippet}
</Story>

<Story name="Disabled" args={{ disabled: true }} />
