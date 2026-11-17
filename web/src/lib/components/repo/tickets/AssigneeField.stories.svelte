<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import { expect, userEvent, waitFor, within } from "storybook/test";
	import AssigneeField from "#lib/components/repo/tickets/AssigneeField.svelte";
	import type { Person } from "#lib/components/repo/tickets/TicketInfoBar.svelte";
	import { mockAccounts } from "#storybook/MockAuth.svelte";

	const { Story } = defineMeta({
		title: "Repo/Tickets/AssigneeField",
		component: AssigneeField,
		tags: ["autodocs"],
		args: { people: mockAccounts }
	});
</script>

<script lang="ts">
	let picked = $state<Person[]>([]);
	let closedWith = $state<Person[]>();
</script>

<Story name="Empty" />

<Story name="One Assignee" args={{ value: [mockAccounts[0]] }} />

<Story name="Several Assignees" args={{ value: mockAccounts }} />

<Story name="Disabled" args={{ value: [mockAccounts[0]], disabled: true }} />

<Story
	name="Picking Several"
	play={async ({ canvasElement }) => {
		const canvas = within(canvasElement);
		const trigger = canvas.getByRole("button", { name: "Assignees" });
		await expect(trigger).toHaveTextContent("Select assignees");

		await userEvent.click(trigger);
		await userEvent.click(await canvas.findByRole("option", { name: /alice\.tngl\.sh/ }));
		await userEvent.click(canvas.getByRole("option", { name: /charlie\.tngl\.sh/ }));
		await waitFor(() => expect(trigger).toHaveTextContent("alice.tngl.sh, charlie.tngl.sh"));
		await expect(canvas.getByRole("listbox")).toHaveAttribute("aria-multiselectable", "true");

		await userEvent.click(canvas.getByRole("option", { name: /alice\.tngl\.sh/ }));
		await waitFor(() => expect(trigger).toHaveTextContent(/^charlie\.tngl\.sh$/));

		await userEvent.click(trigger);
		await waitFor(() =>
			expect(canvas.getByTestId("closed-with")).toHaveTextContent("charlie.tngl.sh")
		);
	}}
>
	{#snippet template(args)}
		<AssigneeField
			{...args}
			bind:value={picked}
			onclose={() => (closedWith = $state.snapshot(picked))}
		/>
		<p data-testid="closed-with" class="mt-md typography-paragraph-small">
			{closedWith?.map((person) => person.handle).join(", ")}
		</p>
	{/snippet}
</Story>
