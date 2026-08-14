<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import Bell from "$icon/bell";
	import Button from "$lib/components/ui/Button.svelte";
	import MockAuthProvider from "$lib/components/testing/MockAuthProvider.svelte";
	import Ticket from "./Ticket.svelte";

	const body = `Instead of gating users by repo collaborators, we can use git repo DID as delegated account.

Knot will mint service-auth to access spindle as gitrepo's authority. This way, spindle doesn't have to sync the git repository collaborator ACL table at all, and all permission sets can be controlled from Knot.
`;

	const { Story } = defineMeta({
		title: "Repo/Tickets/Ticket",
		component: Ticket,
		tags: ["autodocs"],
		argTypes: {},
		args: {
			ticket: {
				uri: "at://did:plc:repo/org.tangled.track.ticket/123",
				cid: "bafyreibfko5xzzdptcimcaql4tmsaffgr6jhreyjz3tv6nlh34si6k4u7e",
				rkey: "123",
				title: "proposal: use gitrepo's identity when accessing spindle",
				body: body,
				bodyHtml: null,
				state: "open",
				author: {
					did: "did:plc:alice",
					handle: "boltless.me"
				},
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
</script>

<!-- no edit/delete handlers, so neither button is offered -->
<Story name="Issue Open">
	{#snippet template(args)}
		<MockAuthProvider>
			<Ticket {...args} />
		</MockAuthProvider>
	{/snippet}
</Story>

<Story name="Issue with Actions">
	{#snippet template(args)}
		<MockAuthProvider>
			<Ticket
				{...args}
				ticket={{ ...args.ticket, ...patch }}
				onedit={async (input) => {
					patch = input;
				}}
				ondelete={async () => {
					throw new Error("no-op");
				}}
			>
				{#snippet extraActions()}
					<Button icon={Bell}>Subscribe</Button>
				{/snippet}
			</Ticket>
		</MockAuthProvider>
	{/snippet}
</Story>

<Story name="Issue as Non-Author">
	{#snippet template(args)}
		<MockAuthProvider signedIn={false}>
			<Ticket {...args} onedit={async () => undefined} ondelete={async () => undefined} />
		</MockAuthProvider>
	{/snippet}
</Story>
