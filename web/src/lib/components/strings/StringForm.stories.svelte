<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import { expect, userEvent, waitFor, within } from "storybook/test";
	import MockAuthProvider, {
		mockAccounts
	} from "$lib/components/testing/MockAuthProvider.svelte";
	import StringForm from "./StringForm.svelte";

	const noop = () => undefined;

	const storyAccounts = mockAccounts.slice(0, 2);

	const { Story } = defineMeta({
		title: "Strings/StringForm",
		component: StringForm,
		tags: ["autodocs"],
		args: {
			mode: "create",
			filename: "hello.rs",
			description: "a tiny snippet",
			content: 'fn main() {\n\tprintln!("hello");\n}',
			onsaved: noop,
			oncancel: noop
		}
	});
</script>

<Story name="Create" />

<Story
	name="Publishing as another account"
	play={async ({ canvasElement }) => {
		const canvas = within(canvasElement);
		await userEvent.click(canvas.getByRole("button", { name: /publish as alice/i }));
		await userEvent.click(await canvas.findByRole("menuitem", { name: /bob/i }));
		await waitFor(() =>
			expect(canvas.getByRole("button", { name: /publish as bob/i })).toBeVisible()
		);
	}}
>
	{#snippet template(args)}
		<MockAuthProvider accounts={storyAccounts}>
			<StringForm {...args} />
		</MockAuthProvider>
	{/snippet}
</Story>

<Story
	name="Editing has no picker"
	args={{ mode: "edit", rkey: "3l7abc" }}
	play={async ({ canvasElement }) => {
		const canvas = within(canvasElement);
		expect(canvas.queryByRole("button", { name: /publish as/i })).toBeNull();
		await waitFor(() => expect(canvas.getByRole("button", { name: "Publish" })).toBeVisible());
	}}
>
	{#snippet template(args)}
		<MockAuthProvider accounts={storyAccounts}>
			<StringForm {...args} />
		</MockAuthProvider>
	{/snippet}
</Story>
