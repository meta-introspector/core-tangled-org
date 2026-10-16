<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import { expect, userEvent, waitFor, within } from "storybook/test";
	import TicketForm from "#lib/components/repo/tickets/TicketForm.svelte";

	// no-ops; submitting is inert here (needs an authed agent context)
	const noop = () => undefined;
	const noopAsyncFail = async () => {
		throw new Error("no-op");
	};

	const { Story } = defineMeta({
		title: "Repo/Tickets/TicketForm",
		component: TicketForm,
		tags: ["autodocs"],
		argTypes: {
			mode: {
				control: { type: "inline-radio" },
				options: ["create", "edit"]
			}
		},
		args: {
			markup: { repo: "tangled.org/core", ref: "main", host: "tangled.org" },
			mode: "create",
			onsubmit: noopAsyncFail,
			oncancel: noop
		}
	});
</script>

<Story name="Create" />
<Story
	name="Edit"
	args={{
		mode: "edit",
		title: "Add a full trending repositories view",
		body: "I'd like a `/trending` view that shows more than the five repositories in the sidebar."
	}}
/>

<Story
	name="Edit Pull Request"
	args={{
		mode: "edit",
		title: "spindle: enable cross-project caching for CI workflows",
		body: "Shares the nix store between workflow runs.",
		targetBranch: "master",
		branches: ["master", "dev", "release/1.x"],
		defaultBranch: "master",
		canEditAssignee: true,
		assignee: { did: "did:plc:wshs7t2adsemcrrd4snkeqli", handle: "alice.tngl.sh" }
	}}
/>

<Story
	name="Edit Pull Request without git"
	args={{
		mode: "edit",
		title: "spindle: enable cross-project caching for CI workflows",
		body: "Shares the nix store between workflow runs.",
		targetBranch: "master"
	}}
	play={async ({ canvasElement }) => {
		const canvas = within(canvasElement);
		await expect(canvas.getByRole("alert")).toHaveTextContent(
			"Target branch can't be changed: this repository doesn't support git"
		);
	}}
/>

<!-- fills the form and submits with ctrl+enter against a fake `onsubmit` that rejects, showing the error alert -->
<Story
	name="Failed submission"
	play={async ({ canvasElement }) => {
		const canvas = within(canvasElement);
		await userEvent.type(canvas.getByLabelText("Title"), "Something broke");
		await userEvent.type(
			canvas.getByPlaceholderText(/describe your ticket/i),
			"details{Control>}{Enter}{/Control}"
		);
		await waitFor(() => expect(canvas.getByRole("alert")).toHaveTextContent(/no-op/i));
	}}
>
	{#snippet template(args)}
		<TicketForm {...args} />
	{/snippet}
</Story>
