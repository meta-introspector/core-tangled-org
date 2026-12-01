<script module lang="ts">
	import { PDS } from "#lib/api/cob.ts";
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import { resolve } from "$app/paths";
	import { expect, fn, userEvent, waitFor, within } from "storybook/test";
	import Bell from "$icon/bell";
	import Button from "#lib/components/ui/Button.svelte";
	import Ticket from "#lib/components/repo/tickets/Ticket.svelte";
	import { mockAccounts } from "#storybook/MockAuth.svelte";
	import { moderationPage } from "#storybook/moderation.ts";

	const body = `Instead of gating users by repo collaborators, we can use git repo DID as delegated account.

Knot will mint service-auth to access spindle as gitrepo's authority. This way, spindle doesn't have to sync the git repository collaborator ACL table at all, and all permission sets can be controlled from Knot.
`;

	const startEditing = async (canvas: ReturnType<typeof within>) => {
		await userEvent.click(canvas.getByRole("button", { name: /more actions for/i }));
		await userEvent.click(await canvas.findByRole("menuitem", { name: "Edit" }));
	};

	// a write that never answers keeps the form open, so the story ends before it unmounts
	const unanswered = () => fn(() => new Promise<void>(() => undefined));
	const writes = () => ({ onedit: unanswered(), onAssigneesChange: unanswered() });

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
			markup: { repo: "tangled.org/core", ref: "main", host: "tangled.org" },
			target: PDS,
			privateRepo: false
		}
	});
</script>

<script lang="ts">
	// the parent owns the record: Ticket closes the form, the caller applies the edit.
	// a real caller writes to the pds first; this one just keeps the patch locally.
	let patch = $state<{ title: string; body: string } | undefined>();

	const otherAuthor = mockAccounts[1];
	const targetBranchHref = resolve("/[handle]/[repo]", { handle: "tangled.org", repo: "core" });
	const sourceBranchHref = resolve("/[handle]/[repo]/tree/[ref]", {
		handle: "tangled.org",
		repo: "core",
		ref: "sl/knot2-keepcommit"
	});
</script>

<!-- no edit/delete handlers, so neither button is offered -->
<Story name="Issue Open" parameters={{ auth: true }} />

<Story
	name="Issue with Markdown Title"
	parameters={{ auth: true }}
	args={{
		ticket: {
			uri: "at://did:plc:repo/org.tangled.track.ticket/123",
			cid: "bafyreibfko5xzzdptcimcaql4tmsaffgr6jhreyjz3tv6nlh34si6k4u7e",
			rkey: "123",
			title: "appview: **don't** panic on `nil` labels, see [docs](https://docs.tangled.org)",
			body,
			state: "open",
			author: mockAccounts[0],
			createdAt: "2025-06-01T10:30:00Z",
			targetBranch: undefined
		}
	}}
	play={async ({ canvasElement }) => {
		const title = within(canvasElement).getByTestId("ticketTitle");
		expect(title.querySelector("code")).toHaveTextContent("nil");
		expect(title.querySelector("strong")).toHaveTextContent("don't");
		expect(title.querySelector("a")).toBeNull();
		expect(title).toHaveTextContent("appview: don't panic on nil labels, see docs");
	}}
/>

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
		for (const tag of canvas.getAllByTestId("sourceBranchTag"))
			expect(tag.closest("a")).toHaveAttribute("href", sourceBranchHref);
	}}
>
	{#snippet template(args)}
		<Ticket
			{...args}
			ticket={{ ...args.ticket, targetBranch: "master" }}
			assignees={[args.ticket.author]}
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
			assignees={[args.ticket.author]}
			source={{ kind: "patch" }}
		/>
	{/snippet}
</Story>

<Story name="Pull Request Assigned to Someone Else" parameters={{ auth: true }}>
	{#snippet template(args)}
		<Ticket
			{...args}
			ticket={{ ...args.ticket, targetBranch: "master" }}
			assignees={[otherAuthor]}
			assigneeOptions={mockAccounts}
			canEditAssignee
			{targetBranchHref}
		/>
	{/snippet}
</Story>

<Story
	name="Pull Request Assigned to Several People"
	parameters={{ auth: true }}
	play={async ({ canvasElement }) => {
		const canvas = within(canvasElement);
		const [assignees] = canvas.getAllByTestId("assignees");
		expect(assignees).toHaveTextContent("bob.tngl.sh");
		expect(assignees).toHaveTextContent("charlie.tngl.sh");
		expect(assignees).not.toHaveTextContent("alice.tngl.sh");
	}}
>
	{#snippet template(args)}
		<Ticket
			{...args}
			ticket={{ ...args.ticket, targetBranch: "master" }}
			assignees={mockAccounts}
			{targetBranchHref}
		/>
	{/snippet}
</Story>

<Story
	name="Pull Request Editing Assignees"
	parameters={{ auth: true }}
	play={async ({ canvasElement }) => {
		const canvas = within(canvasElement);
		await userEvent.click(canvas.getByRole("button", { name: /more actions for/i }));
		await userEvent.click(await canvas.findByRole("menuitem", { name: "Edit" }));
		await userEvent.click(await canvas.findByRole("button", { name: "Assignees" }));
		await userEvent.click(await canvas.findByRole("option", { name: /charlie\.tngl\.sh/ }));
		await waitFor(() =>
			expect(canvas.getByRole("button", { name: "Assignees" })).toHaveTextContent(
				"alice.tngl.sh, charlie.tngl.sh"
			)
		);
		await userEvent.click(canvas.getByRole("option", { name: /alice\.tngl\.sh/ }));
		await waitFor(() =>
			expect(canvas.getByRole("button", { name: "Assignees" })).toHaveTextContent(
				/^charlie\.tngl\.sh$/
			)
		);
	}}
>
	{#snippet template(args)}
		<Ticket
			{...args}
			ticket={{ ...args.ticket, targetBranch: "master" }}
			assignees={[args.ticket.author]}
			assigneeOptions={mockAccounts}
			canEditAssignee
			onedit={async () => undefined}
		/>
	{/snippet}
</Story>

<Story
	name="Pull Request Saving Only Assignees"
	parameters={{ auth: true }}
	args={writes()}
	play={async ({ canvasElement, args }) => {
		const canvas = within(canvasElement);
		await startEditing(canvas);
		await userEvent.click(await canvas.findByRole("button", { name: "Assignees" }));
		await userEvent.click(await canvas.findByRole("option", { name: /charlie\.tngl\.sh/ }));
		await userEvent.click(canvas.getByRole("button", { name: "Save" }));
		await waitFor(() => {
			expect(args.onedit).not.toHaveBeenCalled();
			expect(args.onAssigneesChange).toHaveBeenCalledOnce();
		});
		expect(args.onAssigneesChange).toHaveBeenCalledWith([
			expect.objectContaining({ handle: "alice.tngl.sh" }),
			expect.objectContaining({ handle: "charlie.tngl.sh" })
		]);
	}}
>
	{#snippet template(args)}
		<Ticket
			{...args}
			ticket={{ ...args.ticket, targetBranch: "master" }}
			assignees={[args.ticket.author]}
			assigneeOptions={mockAccounts}
			canEditAssignee
		/>
	{/snippet}
</Story>

<Story
	name="Pull Request Saving Only a New Title"
	parameters={{ auth: true }}
	args={writes()}
	play={async ({ canvasElement, args }) => {
		const canvas = within(canvasElement);
		await startEditing(canvas);
		await userEvent.type(canvas.getByLabelText("Title"), " again");
		await userEvent.click(canvas.getByRole("button", { name: "Save" }));
		await waitFor(() => expect(args.onedit).toHaveBeenCalledOnce());
		expect(args.onedit).toHaveBeenCalledWith(
			expect.objectContaining({ title: expect.stringMatching(/ again$/) })
		);
		expect(args.onAssigneesChange).not.toHaveBeenCalled();
	}}
>
	{#snippet template(args)}
		<Ticket
			{...args}
			ticket={{ ...args.ticket, targetBranch: "master" }}
			assignees={[args.ticket.author]}
			assigneeOptions={mockAccounts}
			canEditAssignee
		/>
	{/snippet}
</Story>

<Story
	name="Pull Request Saving Nothing"
	parameters={{ auth: true }}
	args={writes()}
	play={async ({ canvasElement, args }) => {
		const canvas = within(canvasElement);
		await startEditing(canvas);
		await userEvent.click(canvas.getByRole("button", { name: "Save" }));
		await waitFor(() => expect(canvas.queryByRole("button", { name: "Save" })).toBeNull());
		expect(args.onedit).not.toHaveBeenCalled();
		expect(args.onAssigneesChange).not.toHaveBeenCalled();
	}}
>
	{#snippet template(args)}
		<Ticket
			{...args}
			ticket={{ ...args.ticket, targetBranch: "master" }}
			assignees={[args.ticket.author]}
			assigneeOptions={mockAccounts}
			canEditAssignee
		/>
	{/snippet}
</Story>
