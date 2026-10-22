<script module lang="ts">
	import { defineMeta, type StoryContext } from "@storybook/addon-svelte-csf";
	import { expect, userEvent, waitFor, within } from "storybook/test";
	import EmailsTab from "#lib/components/settings/tabs/EmailsTab.svelte";
	import {
		deliberiUrl,
		emails,
		failed,
		installEmailFetch,
		ok,
		pending,
		primaryEmail,
		secondaryEmail,
		serviceAuth,
		unverifiedEmail
	} from "#fixtures/emails.ts";

	type PlayContext = Pick<StoryContext<Record<string, unknown>>, "canvas">;

	const rowOf = async (canvas: PlayContext["canvas"], address: string) => {
		const row = (await canvas.findByText(address)).closest("div");
		if (!row) throw new Error(`no row for ${address}`);
		return within(row);
	};

	const listed = async ({ canvas }: PlayContext) => {
		const primary = await rowOf(canvas, primaryEmail);
		await expect(primary.getByText("Primary")).toBeVisible();
		await expect(primary.queryByRole("button")).toBeNull();
		const secondary = await rowOf(canvas, secondaryEmail);
		await expect(secondary.getByRole("button", { name: /set as primary/i })).toBeEnabled();
		const unverified = await rowOf(canvas, unverifiedEmail);
		await expect(unverified.getByText("Unverified")).toBeVisible();
		await expect(unverified.getByRole("button", { name: /resend link/i })).toBeEnabled();
	};

	const loadFailed = async ({ canvas }: PlayContext) => {
		await expect(await canvas.findByText(/Unable to reach the email service/)).toBeVisible();
	};

	const sessionRejected = async ({ canvas }: PlayContext) => {
		await expect(
			await canvas.findByText(/Unable to confirm your session with the email service/)
		).toBeVisible();
	};

	const resending = async ({ canvas }: PlayContext) => {
		const row = await rowOf(canvas, unverifiedEmail);
		await userEvent.click(row.getByRole("button", { name: /resend link/i }));
		await expect(
			await canvas.findByText(`A new verification link was sent to ${unverifiedEmail}.`)
		).toBeVisible();
	};

	const settingPrimary = async ({ canvas }: PlayContext) => {
		const row = await rowOf(canvas, secondaryEmail);
		await userEvent.click(row.getByRole("button", { name: /set as primary/i }));
		await waitFor(() => expect(row.getByText("Primary")).toBeVisible());
		const former = await rowOf(canvas, primaryEmail);
		await expect(former.queryByText("Primary")).toBeNull();
		await expect(former.getByRole("button", { name: /set as primary/i })).toBeVisible();
	};

	const deleting = async ({ canvas }: PlayContext) => {
		const row = await rowOf(canvas, unverifiedEmail);
		await userEvent.click(row.getByRole("button", { name: /delete/i }));
		const dialog = within(document.body).getByRole("dialog");
		await waitFor(() => expect(dialog).toBeVisible());
		await expect(within(dialog).getByText("Delete email?")).toBeInTheDocument();
		await expect(canvas.getByText(unverifiedEmail)).toBeInTheDocument();
		await userEvent.click(within(dialog).getByRole("button", { name: "Delete" }));
		await waitFor(() => expect(canvas.queryByText(unverifiedEmail)).toBeNull());
	};

	const actionFailed = async ({ canvas }: PlayContext) => {
		const row = await rowOf(canvas, unverifiedEmail);
		await userEvent.click(row.getByRole("button", { name: /resend link/i }));
		await expect(await canvas.findByText(/Unable to reach the email service/)).toBeVisible();
	};

	const { Story } = defineMeta({
		title: "Settings/EmailsTab",
		component: EmailsTab,
		tags: ["autodocs"],
		parameters: {
			auth: { respond: serviceAuth },
			sveltekit_experimental: {
				state: { page: { data: { publicConfig: { deliberiUrl } } } }
			}
		},
		beforeEach: installEmailFetch
	});
</script>

<Story name="Loading" parameters={{ deliberi: { listEmails: pending } }} />

<Story name="Empty" parameters={{ deliberi: { listEmails: ok({ emails: [] }) } }} />

<Story name="Listed" play={listed} parameters={{ deliberi: { listEmails: ok({ emails }) } }} />

<Story
	name="Load failed"
	play={loadFailed}
	parameters={{ deliberi: { listEmails: failed(503) } }}
/>

<Story
	name="Session rejected"
	play={sessionRejected}
	parameters={{ deliberi: { listEmails: failed(401, "signature verification failed") } }}
/>

<Story
	name="Resending a link"
	play={resending}
	parameters={{ deliberi: { listEmails: ok({ emails }), addEmail: ok() } }}
/>

<Story
	name="Setting primary"
	play={settingPrimary}
	parameters={{ deliberi: { listEmails: ok({ emails }), setPrimaryEmail: ok() } }}
/>

<Story
	name="Deleting"
	play={deleting}
	parameters={{ deliberi: { listEmails: ok({ emails }), deleteEmail: ok() } }}
/>

<Story
	name="Action failed"
	play={actionFailed}
	parameters={{ deliberi: { listEmails: ok({ emails }), addEmail: failed(500) } }}
/>
