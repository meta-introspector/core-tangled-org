<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import { resolve } from "$app/paths";
	import { expect, userEvent, waitFor, within } from "storybook/test";
	import Bell from "$icon/bell";
	import Button from "#lib/components/ui/Button.svelte";
	import Ticket from "#lib/components/repo/tickets/Ticket.svelte";
	import { mockAccounts } from "#storybook/MockAuth.svelte";
	import { moderationPage } from "#storybook/moderation.ts";

	const body = `Instead of gating users by repo collaborators, we can use git repo DID as delegated account.

Knot will mint service-auth to access spindle as gitrepo's authority. This way, spindle doesn't have to sync the git repository collaborator ACL table at all, and all permission sets can be controlled from Knot.
`;

	const { Story } = defineMeta({
		title: "Repo/Tickets/Ticket",
		component: Ticket,
		tags: ["autodocs"],
		args: {
			ticket: {
				uri: "at://did:plc:repo/org.tangled.track.ticket/123",
				cid: "bafyreibfko5xzzdptcimcaql4tmsaffgr6jhreyjz3tv6nlh34si6k4u7e",
				rkey: "123",
				title: "proposal: use gitrepo's identity when accessing spindle",
				body: body,
				state: "open",
				author: mockAccounts[0],
				createdAt: "2025-06-01T10:30:00Z",
				targetBranch: undefined
			},
			markup: { repo: "tangled.org/core", ref: "main", host: "tangled.org" }
		}
	});
</script>

<script lang="ts">
	// the parent owns the record: Ticket closes the form, the caller applies the edit.
	// a real caller writes to the pds first; this one just keeps the patch locally.
	let patch = $state<{ title: string; body: string } | undefined>();

	const otherAuthor = mockAccounts[1];
	const targetBranchHref = resolve("/[handle]/[repo]/commits/[ref]", {
		handle: "tangled.org",
		repo: "core",
		ref: "master"
	});
	const sourceBranchHref = resolve("/[handle]/[repo]/commits/[ref]", {
		handle: "tangled.org",
		repo: "core",
		ref: "sl/knot2-keepcommit"
	});
</script>

<!-- no edit/delete handlers, so neither button is offered -->
<Story name="Issue Open" parameters={{ auth: true }} />

<Story name="Issue with Actions" parameters={{ auth: true }}>
	{#snippet template(args)}
		<Ticket
			{...args}
			ticket={{ ...args.ticket, ...patch }}
			onedit={async (input) => {
				patch = input;
			}}
			canDelete
			ondelete={async () => {
				throw new Error("no-op");
			}}
		>
			{#snippet extraActions()}
				<Button icon={Bell}>Subscribe</Button>
			{/snippet}
		</Ticket>
	{/snippet}
</Story>

<Story name="Issue as Non-Author" parameters={{ auth: false }}>
	{#snippet template(args)}
		<Ticket {...args} onedit={async () => undefined} ondelete={async () => undefined} />
	{/snippet}
</Story>

<Story name="Issue as Other User" parameters={{ auth: true, ...moderationPage }}>
	{#snippet template(args)}
		<Ticket {...args} ticket={{ ...args.ticket, author: otherAuthor }} />
	{/snippet}
</Story>

<Story
	name="Pull Request as Other User"
	parameters={{ auth: true, ...moderationPage }}
	play={async ({ canvasElement }) => {
		const canvas = within(canvasElement);
		await userEvent.click(canvas.getByRole("button", { name: /more actions for/i }));
		const report = await canvas.findByRole("menuitem", { name: /report pull request/i });
		await waitFor(() => expect(report).toBeVisible());
		const items = canvas.getAllByRole("menuitem");
		const copy = canvas.getByRole("menuitem", { name: /copy at uri/i });
		expect(items[items.indexOf(report) - 1]).toBe(copy);
	}}
>
	{#snippet template(args)}
		<Ticket
			{...args}
			ticket={{
				...args.ticket,
				title: "spindle: enable cross-project caching for CI workflows",
				author: otherAuthor,
				targetBranch: "master"
			}}
		/>
	{/snippet}
</Story>

<Story
	name="Pull Request Assigned to Author"
	parameters={{ auth: true }}
	play={async ({ canvasElement }) => {
		const canvas = within(canvasElement);
		// both branches go to their commits; the copy button sits in the source pill,
		// beside its link rather than in it, so copying never navigates
		for (const tag of canvas.getAllByTestId("targetBranchTag"))
			expect(tag).toHaveAttribute("href", targetBranchHref);
		for (const tag of canvas.getAllByTestId("sourceBranchTag")) {
			expect(tag.querySelector("a")).toHaveAttribute("href", sourceBranchHref);
			expect(tag).toHaveTextContent("sl/knot2-keepcommit");
			// one of the two info bars is hidden at any width
			const copy = within(tag).getByRole("button", {
				name: "Copy branch name",
				hidden: true
			});
			expect(copy.closest("a")).toBeNull();
		}
	}}
>
	{#snippet template(args)}
		<Ticket
			{...args}
			ticket={{ ...args.ticket, targetBranch: "master" }}
			assignee={args.ticket.author}
			assigneeOptions={mockAccounts}
			canEditAssignee
			source={{ kind: "branch", branch: "sl/knot2-keepcommit", href: sourceBranchHref }}
			{targetBranchHref}
		/>
	{/snippet}
</Story>

<Story
	name="Pull Request From Patch"
	parameters={{ auth: true }}
	play={async ({ canvasElement }) => {
		const canvas = within(canvasElement);
		for (const patch of canvas.getAllByTestId("sourcePatch"))
			expect(patch).toHaveTextContent("from a patch");
		expect(canvas.queryByTestId("sourceBranchTag")).toBeNull();
	}}
>
	{#snippet template(args)}
		<Ticket
			{...args}
			ticket={{ ...args.ticket, targetBranch: "master" }}
			assignee={args.ticket.author}
			source={{ kind: "patch" }}
		/>
	{/snippet}
</Story>

<Story name="Pull Request Assigned to Someone Else" parameters={{ auth: true }}>
	{#snippet template(args)}
		<Ticket
			{...args}
			ticket={{ ...args.ticket, targetBranch: "master" }}
			assignee={otherAuthor}
			assigneeOptions={mockAccounts}
			canEditAssignee
		/>
	{/snippet}
</Story>

<Story
	name="Pull Request Editing Assignee"
	parameters={{ auth: true }}
	play={async ({ canvasElement }) => {
		const canvas = within(canvasElement);
		await userEvent.click(canvas.getByRole("button", { name: /more actions for/i }));
		await userEvent.click(await canvas.findByRole("menuitem", { name: "Edit" }));
		await userEvent.click(await canvas.findByRole("button", { name: "Assignee" }));
		await userEvent.click(await canvas.findByRole("option", { name: /charlie\.tngl\.sh/ }));
		await waitFor(() =>
			expect(canvas.getByRole("button", { name: "Assignee" })).toHaveTextContent(
				"charlie.tngl.sh"
			)
		);
	}}
>
	{#snippet template(args)}
		<Ticket
			{...args}
			ticket={{ ...args.ticket, targetBranch: "master" }}
			assignee={args.ticket.author}
			assigneeOptions={mockAccounts}
			canEditAssignee
			onedit={async () => undefined}
		/>
	{/snippet}
</Story>
