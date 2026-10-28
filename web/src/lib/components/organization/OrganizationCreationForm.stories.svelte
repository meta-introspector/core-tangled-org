<script module lang="ts">
	import { defineMeta, type StoryContext } from "@storybook/addon-svelte-csf";
	import type { ComponentProps } from "svelte";
	import { expect, userEvent } from "storybook/test";
	import OrganizationCreationForm from "#lib/components/organization/OrganizationCreationForm.svelte";
	import Card from "#lib/components/ui/Card.svelte";
	import {
		created,
		delegationConfig,
		handleDomain,
		installGateFetch,
		offline,
		orgNameOf,
		pdsAnswers,
		refused
	} from "#fixtures/orgCreate.ts";

	type PlayContext = Pick<StoryContext<Record<string, unknown>>, "canvas" | "parameters">;

	const submit = async ({ canvas, parameters }: PlayContext) => {
		await userEvent.type(canvas.getByLabelText("Organization name"), orgNameOf(parameters));
		await userEvent.click(canvas.getByRole("button", { name: "Create organization" }));
	};

	const failsWith = (message: string) => async (context: PlayContext) => {
		await submit(context);
		await expect(await context.canvas.findByRole("alert")).toHaveTextContent(message);
	};

	const invalidName = async ({ canvas }: PlayContext) => {
		await userEvent.type(canvas.getByLabelText("Organization name"), "Acme Corp");
		await expect(canvas.getByRole("button", { name: "Create organization" })).toBeDisabled();
		await expect(
			canvas.getByText("Use 4–63 lowercase letters, digits, or hyphens.")
		).toBeVisible();
	};

	const setupUnfinished =
		(reason: string | RegExp) =>
		async ({ canvas, parameters }: PlayContext) => {
			await submit({ canvas, parameters });
			const status = await canvas.findByRole("status");
			await expect(status).toHaveTextContent(
				`${orgNameOf(parameters)}.${handleDomain} was created, but its setup didn't finish. Retry setup to complete it.`
			);
			await expect(status).toHaveTextContent(reason);
			await expect(canvas.getByRole("button", { name: "Retry setup" })).toBeEnabled();
			await expect(
				canvas.getByRole("button", { name: "Continue to organization" })
			).toBeEnabled();
		};

	const { Story } = defineMeta({
		title: "Organization/OrganizationCreationForm",
		component: OrganizationCreationForm,
		tags: ["autodocs"],
		parameters: {
			auth: { accounts: 3, respond: pdsAnswers() },
			sveltekit_experimental: {
				state: { page: { data: { publicConfig: delegationConfig } } }
			},
			docs: { story: { autoplay: true } }
		},
		beforeEach: installGateFetch
	});
</script>

{#snippet page(children: import("svelte").Snippet)}
	<div class="mx-auto w-full max-w-medium">
		<div class="px-xl py-xs">
			<h1 class="typography-heading-4 font-bold text-foreground-default">
				Create an organization
			</h1>
			<p class="mb-2xs typography-paragraph-small text-foreground-subtle">
				Organizations gather repositories and people under a shared handle.
			</p>
		</div>
		<Card padding="none">{@render children()}</Card>
	</div>
{/snippet}

{#snippet stacked(args: ComponentProps<typeof OrganizationCreationForm>)}
	{#snippet form()}
		<OrganizationCreationForm {...args} class="p-xl" />
	{/snippet}
	{@render page(form)}
{/snippet}

<Story name="Stacked" template={stacked} />

<Story name="One account" parameters={{ auth: { accounts: 1 } }} template={stacked} />

<Story name="Row" args={{ layout: "row", cancelHref: "/settings/organizations" }}>
	{#snippet template(args)}
		<div class="mx-auto w-full max-w-medium p-md">
			<OrganizationCreationForm {...args} />
		</div>
	{/snippet}
</Story>

<Story name="Invalid name" template={stacked} play={invalidName} />

<Story
	name="Name taken"
	template={stacked}
	parameters={{
		gate: refused(400, "HandleNotAvailable", "Handle already taken"),
		orgName: "taken"
	}}
	play={failsWith("This organization name is taken. Choose another one.")}
/>

<Story
	name="Name not allowed"
	template={stacked}
	parameters={{ gate: refused(400, "InvalidHandle"), orgName: "banned" }}
	play={failsWith("This organization name isn't allowed. Choose another one.")}
/>

<Story
	name="Email not verified"
	template={stacked}
	parameters={{ gate: refused(403, "VerifiedEmailRequired"), orgName: "unverified" }}
	play={failsWith(
		"Verify an email address in Settings → Emails before creating an organization."
	)}
/>

<Story
	name="Service unavailable"
	template={stacked}
	parameters={{ gate: refused(502, "UpstreamUnavailable"), orgName: "outage" }}
	play={failsWith(
		"Organization creation is temporarily unavailable. Try again in a few minutes."
	)}
/>

<Story
	name="Refused with a server message"
	template={stacked}
	parameters={{
		gate: refused(
			400,
			"InvalidDelegation",
			"Invite-only registration requires an existing account on this PDS"
		),
		orgName: "invite"
	}}
	play={failsWith("Invite-only registration requires an existing account on this PDS.")}
/>

<Story
	name="Refused without a message"
	template={stacked}
	parameters={{ gate: refused(429, "RateLimitExceeded"), orgName: "ratelimited" }}
	play={failsWith("Unable to create the organization. Try again.")}
/>

<Story
	name="Permission missing"
	template={stacked}
	parameters={{ auth: { accounts: 3, respond: pdsAnswers({ serviceAuth: 403 }) } }}
	play={failsWith("Sign in again to grant Tangled permission to create organizations.")}
/>

<Story
	name="PDS error"
	template={stacked}
	parameters={{ auth: { accounts: 3, respond: pdsAnswers({ serviceAuth: 500 }) } }}
	play={failsWith("Unable to confirm your account with your PDS. Try again.")}
/>

<Story
	name="Offline"
	template={stacked}
	parameters={{ gate: offline, orgName: "offline" }}
	play={failsWith("Unable to reach Tangled. Check your connection and try again.")}
/>

<Story
	name="Different owner"
	template={stacked}
	parameters={{ gate: created("did:plc:org", "did:plc:mallory"), orgName: "elsewhere" }}
	play={failsWith(
		"The organization was created under a different account than the one you chose. Sign out, sign back in, and try again."
	)}
/>

<Story
	name="Setup unfinished: profile"
	template={stacked}
	parameters={{
		auth: { accounts: 3, respond: pdsAnswers({ getRecord: 500 }) },
		gate: created("did:plc:alice"),
		orgName: "profile"
	}}
	play={setupUnfinished("Unable to save the organization's profile (Repo is not ready yet).")}
/>

<Story
	name="Setup unfinished: session"
	template={stacked}
	parameters={{ gate: created("did:plc:org"), orgName: "session" }}
	play={setupUnfinished(/Unable to sign in to the organization account \(.+\)\./)}
/>
