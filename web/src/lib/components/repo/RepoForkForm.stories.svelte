<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import { expect, userEvent, waitFor } from "storybook/test";
	import { clear } from "#lib/api/cache.ts";
	import { LIST_DELEGATES_ENDPOINT } from "#lib/api/tranquil.ts";
	import repoRepoforkformSkeletonFixture from "#lib/bones/repo-repoforkform--skeleton-fixture.bones.json";
	import RepoForkForm from "#lib/components/repo/RepoForkForm.svelte";
	import type { RepoInfo } from "#lib/components/repo/types.ts";
	import Bones from "#lib/components/ui/Bones.svelte";
	import { installFetch } from "#storybook/installFetch.ts";
	import { hang, serviceAuth } from "#storybook/respond.ts";

	const ARRIVES_AFTER_MS = 1500;
	const org = { did: "did:plc:acme", handle: "acme.orgs.example.test" };

	const repo: RepoInfo = {
		uri: "at://did:plc:alice/sh.tangled.repo/meow",
		rkey: "meow",
		name: "meow",
		ownerDid: "did:plc:alice",
		ownerHandle: "alice.tngl.sh",
		repoDid: "did:plc:meow",
		knot: "knot1.tangled.sh",
		private: false,
		description: "a small repository",
		git: { defaultBranch: "main", isEmpty: false }
	};

	const arrival = () => new Promise((resolve) => setTimeout(resolve, ARRIVES_AFTER_MS));

	const installOrgs = ({ parameters }: { parameters: Record<string, unknown> }) => {
		clear();
		const arrive = parameters.orgsArrive as boolean | undefined;
		return installFetch((url) => {
			if (!url.pathname.includes(LIST_DELEGATES_ENDPOINT)) return;
			if (!arrive) return hang();
			const grantedAt = "2026-10-01T00:00:00.000Z";
			return arrival().then(() =>
				Response.json({ accounts: [{ ...org, grantedAt, grantedScopes: "atproto" }] })
			);
		});
	};

	const { Story } = defineMeta({
		title: "Repo/RepoForkForm",
		component: RepoForkForm,
		args: {
			repo,
			bobbinUrl: "https://bobbin.example.test",
			delegationDid: "did:web:gate.example.test"
		},
		parameters: { auth: { respond: serviceAuth } },
		beforeEach: installOrgs
	});
</script>

<Story
	name="Skeleton fixture"
	parameters={{
		sveltekit_experimental: {
			state: {
				page: {
					data: {
						publicConfig: {
							primaryKnotHostname: "knot1.tangled.sh",
							primarySpindleHostname: "spindle.tangled.sh"
						}
					}
				}
			}
		}
	}}
	play={async ({ canvas, canvasElement }) => {
		await expect(
			await canvas.findByRole("button", { name: /^Repository owner/ })
		).toBeVisible();
		await expect(
			await canvas.findByRole("radio", { name: "Hosted by Tangled (knot1.tangled.sh)" })
		).toBeChecked();
		await expect(Math.round(canvasElement.getBoundingClientRect().height)).toBe(
			repoRepoforkformSkeletonFixture.breakpoints["1024"].height
		);
	}}
/>

<Story
	name="Organizations loading"
	play={async ({ canvas }) => {
		await userEvent.click(await canvas.findByRole("button", { name: /^Repository owner/ }));
		await waitFor(() => expect(canvas.getByText("Loading...")).toBeVisible());
	}}
/>

<Story
	name="Organizations arrive late"
	parameters={{ orgsArrive: true }}
	play={async ({ canvas }) => {
		const trigger = await canvas.findByRole("button", { name: /^Repository owner/ });
		const input = canvas.getByPlaceholderText("repository-name");
		const before = input.getBoundingClientRect().toJSON();
		await waitFor(() => expect(canvas.getByText(org.handle)).toBeInTheDocument(), {
			timeout: ARRIVES_AFTER_MS * 3
		});
		await expect(input.getBoundingClientRect().toJSON()).toEqual(before);
		await userEvent.click(trigger);
		await waitFor(() => expect(canvas.getByText(org.handle)).toBeVisible());
	}}
/>

<Story
	name="Page placeholder swaps to the form"
	play={async ({ canvas }) => {
		await waitFor(() => expect(canvas.getByPlaceholderText("repository-name")).toBeVisible(), {
			timeout: ARRIVES_AFTER_MS * 3
		});
	}}
>
	{#snippet template(args)}
		{#await arrival()}
			<Bones capture={repoRepoforkformSkeletonFixture} />
		{:then}
			<RepoForkForm {...args} />
		{/await}
	{/snippet}
</Story>
