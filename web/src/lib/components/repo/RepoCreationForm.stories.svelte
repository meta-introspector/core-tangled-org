<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import { expect, userEvent, waitFor } from "storybook/test";
	import BookPlus from "$icon/book-plus";
	import { LIST_DELEGATES_ENDPOINT } from "#lib/api/tranquil.ts";
	import RepoCreationForm from "#lib/components/repo/RepoCreationForm.svelte";
	import Card from "#lib/components/ui/Card.svelte";
	import { installFetch } from "#storybook/installFetch.ts";
	import { STORYBOOK_BOBBIN_URL } from "#storybook/publicConfig.ts";
	import { hang, serviceAuth } from "#storybook/respond.ts";

	const org = { did: "did:plc:acme", handle: "acme.orgs.example.test" };

	const delegates = () =>
		Response.json({
			accounts: [
				{
					did: org.did,
					handle: org.handle,
					grantedAt: "2026-10-01T00:00:00.000Z",
					grantedScopes: "atproto"
				}
			]
		});

	type Answer = "hang" | "answer";
	interface Loading {
		orgs?: Answer | (() => Promise<Response>);
		preferences?: Answer;
		members?: Answer;
	}

	let orgsHeld = Promise.withResolvers<void>();
	const heldOrgs = () => orgsHeld.promise.then(delegates);

	const installLoading = ({ parameters }: { parameters: Record<string, unknown> }) => {
		const loading = (parameters.loading ?? {}) as Loading;
		orgsHeld = Promise.withResolvers<void>();
		return installFetch((url) => {
			if (url.pathname.includes(LIST_DELEGATES_ENDPOINT)) {
				const orgs = loading.orgs ?? "answer";
				if (orgs === "hang") return hang();
				return orgs === "answer" ? delegates() : orgs();
			}
			if (url.origin === STORYBOOK_BOBBIN_URL) {
				return loading.preferences === "hang"
					? hang()
					: Response.json({ error: "NotFound" }, { status: 400 });
			}
			if (loading.members === "hang") return hang();
		});
	};

	const { Story } = defineMeta({
		title: "Repo/RepoCreationForm",
		component: RepoCreationForm,
		render: framed,
		parameters: {
			auth: { accounts: 1, respond: serviceAuth },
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
		},
		args: {
			class: "p-xl",
			initial: { name: "", description: "", defaultBranch: "main" },
			delegationDid: "did:web:gate.example.test",
			canBePrivate: true,
			submitLabel: "Create repository",
			pendingLabel: "Creating repository…",
			icon: BookPlus,
			submit: () => new Promise<never>(() => {})
		},
		beforeEach: installLoading
	});
</script>

{#snippet framed(args: import("svelte").ComponentProps<typeof RepoCreationForm>)}
	<div class="mx-auto w-full max-w-medium">
		<Card padding="none"><RepoCreationForm {...args} /></Card>
	</div>
{/snippet}

<Story
	name="Loading organizations"
	parameters={{ loading: { orgs: "hang" } }}
	play={async ({ canvas }) => {
		const trigger = await canvas.findByRole("button", { name: /^Repository owner/ });
		await expect(canvas.getByPlaceholderText("repository-name")).toBeVisible();
		await expect(canvas.queryByText(/Loading organizations/)).toBeNull();
		await userEvent.click(trigger);
		await waitFor(() => expect(canvas.getByText("Loading...")).toBeVisible());
	}}
/>

<Story
	name="Organizations arrive without layout shift"
	parameters={{ loading: { orgs: heldOrgs } }}
	play={async ({ canvas }) => {
		const trigger = await canvas.findByRole("button", { name: /^Repository owner/ });
		const measure = () => {
			const input = canvas.getByPlaceholderText("repository-name");
			return [trigger, input, input.parentElement!].map((el) =>
				el.getBoundingClientRect().toJSON()
			);
		};
		const before = measure();
		orgsHeld.resolve();
		await userEvent.click(trigger);
		await waitFor(() => expect(canvas.getByText(org.handle)).toBeVisible());
		await expect(canvas.queryByText("Loading...")).toBeNull();
		await expect(measure()).toEqual(before);
	}}
/>

<Story
	name="Loading knots and spindles"
	parameters={{ loading: { preferences: "hang" } }}
	play={async ({ canvas }) => {
		await canvas.findByRole("button", { name: /^Repository owner/ });
		await expect(canvas.queryByRole("radio", { name: /Hosted by Tangled/ })).toBeNull();
	}}
/>

<Story
	name="Loading organization members"
	args={{ ownerHandle: org.handle }}
	parameters={{ loading: { members: "hang" } }}
	play={async ({ canvas }) => {
		await expect(await canvas.findByText("Loading members…")).toBeVisible();
		await expect(
			canvas.getByRole("button", { name: `Repository owner ${org.handle}` })
		).toBeVisible();
	}}
/>

<Story
	name="Everything loaded"
	play={async ({ canvas }) => {
		await expect(
			await canvas.findByRole("radio", { name: "Hosted by Tangled (knot1.tangled.sh)" })
		).toBeChecked();
		await waitFor(() =>
			expect(canvas.queryByRole("button", { name: /^Repository owner/ })).toBeVisible()
		);
	}}
/>

<Story name="Everything loading" parameters={{ loading: { orgs: "hang", preferences: "hang" } }} />
