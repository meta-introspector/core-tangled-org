<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import { expect, userEvent, waitFor, within } from "storybook/test";
	import IssueForm from "#lib/components/repo/issues/IssueForm.svelte";

	// no-ops; submitting is inert here (needs an authed agent context)
	const noop = () => undefined;

	const { Story } = defineMeta({
		title: "Repo/Issues/IssueForm",
		component: IssueForm,
		tags: ["autodocs"],
		argTypes: {
			mode: {
				control: { type: "inline-radio" },
				options: ["create", "edit"]
			}
		},
		args: {
			repoDid: "did:plc:wshs7t2adsemcrrd4snkeqli",
			repo: { knot: "knot1.tangled.sh", private: false },
			markup: { repo: "tangled.org/core", ref: "main", host: "tangled.org" },
			mode: "create",
			onsaved: noop,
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

<!-- fills the form and submits with ctrl+enter against a fake agent that rejects, showing the error alert -->
<Story
	parameters={{ auth: true }}
	name="Failed submission"
	play={async ({ canvasElement }) => {
		const canvas = within(canvasElement);
		await userEvent.type(canvas.getByLabelText(/^title/i), "Something broke");
		await userEvent.type(
			canvas.getByPlaceholderText(/describe your issue/i),
			"details{Control>}{Enter}{/Control}"
		);
		await waitFor(() =>
			expect(canvas.getByRole("alert")).toHaveTextContent(/network request failed/i)
		);
	}}
>
	{#snippet template(args)}
		<IssueForm {...args} />
	{/snippet}
</Story>

<Story
	parameters={{ auth: { accounts: 2 } }}
	name="Opening as another account"
	play={async ({ canvasElement }) => {
		const canvas = within(canvasElement);
		await userEvent.click(canvas.getByRole("button", { name: /open as alice/i }));
		await userEvent.click(await canvas.findByRole("menuitem", { name: /bob/i }));
		await waitFor(() =>
			expect(canvas.getByRole("button", { name: /open as bob/i })).toBeVisible()
		);
	}}
>
	{#snippet template(args)}
		<IssueForm {...args} />
	{/snippet}
</Story>

<Story
	parameters={{ auth: { accounts: 2 } }}
	name="Editing has no picker"
	args={{
		mode: "edit",
		authorDid: "did:plc:alice",
		title: "Add a full trending repositories view",
		body: "I'd like a `/trending` view."
	}}
	play={async ({ canvasElement }) => {
		const canvas = within(canvasElement);
		expect(canvas.queryByRole("button", { name: /open as/i })).toBeNull();
		await waitFor(() => expect(canvas.getByRole("button", { name: "Save" })).toBeVisible());
	}}
>
	{#snippet template(args)}
		<IssueForm {...args} />
	{/snippet}
</Story>
