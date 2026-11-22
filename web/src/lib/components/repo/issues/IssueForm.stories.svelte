<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import { expect, fn, userEvent, waitFor, within } from "storybook/test";
	import { installFetch } from "#storybook/installFetch.ts";
	import IssueForm from "#lib/components/repo/issues/IssueForm.svelte";

	// no-ops; submitting is inert here (needs an authed agent context)
	const noop = () => undefined;

	const created: string[] = [];
	const indexed: string[] = [];
	const pds = (pathname: string, init: RequestInit) => {
		if (pathname.includes("getServiceAuth"))
			return Response.json({ token: "service-auth-jwt" });
		if (!pathname.includes("createRecord")) return new Response(null, { status: 404 });
		const { collection } = JSON.parse(String(init.body)) as { collection: string };
		created.push(collection);
		return Response.json({
			uri: `at://did:plc:alice/${collection}/3lknew`,
			cid: "bafyreibfko5xzzdptcimcaql4tmsaffgr6jhreyjz3tv6nlh34si6k4u7e"
		});
	};
	const knot = () => {
		created.length = 0;
		indexed.length = 0;
		return installFetch((url, init) => {
			if (url.pathname === "/_internal/indexnow") {
				indexed.push(String(init?.body));
				return new Response(null, { status: 204 });
			}
			if (url.host !== "knot1.tangled.sh") return undefined;
			return Response.json({
				uri: "at://did:plc:wshs7t2adsemcrrd4snkeqli/org.tangled.track.ticket/3lkissue",
				cid: "bafyreibfko5xzzdptcimcaql4tmsaffgr6jhreyjz3tv6nlh34si6k4u7e"
			});
		});
	};

	const createIssue = async (canvasElement: HTMLElement, onsaved: unknown) => {
		const canvas = within(canvasElement);
		await userEvent.type(canvas.getByLabelText(/^title/i), "Something broke");
		await userEvent.click(canvas.getByRole("button", { name: "Create issue" }));
		await waitFor(() => expect(onsaved).toHaveBeenCalled());
	};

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

<Story
	name="Created, subscribing the author"
	args={{ onsaved: fn() }}
	parameters={{ auth: { respond: pds } }}
	beforeEach={knot}
	play={async ({ canvasElement, args }) => {
		await createIssue(canvasElement, args.onsaved!);
		await waitFor(() => expect(created).toContain("org.tangled.feed.subscription"));
		await expect(indexed).toHaveLength(1);
	}}
/>

<Story
	name="Created in a private repo, subscribing nobody"
	args={{ onsaved: fn(), repo: { knot: "knot1.tangled.sh", private: true } }}
	parameters={{ auth: { respond: pds } }}
	beforeEach={knot}
	play={async ({ canvasElement, args }) => {
		await createIssue(canvasElement, args.onsaved!);
		await new Promise((resolve) => setTimeout(resolve, 200));
		await expect(created).toEqual([]);
		await expect(indexed).toEqual([]);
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
