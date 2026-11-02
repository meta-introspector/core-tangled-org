<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import { expect, userEvent, waitFor } from "storybook/test";
	import AddEmailRoute from "#routes/settings/emails/new/+page.svelte";
	import {
		deliberiUrl,
		failed,
		installEmailFetch,
		ok,
		pending,
		unverifiedEmail
	} from "#fixtures/emails.ts";
	import type { PlayContext } from "#storybook/play.ts";
	import { serviceAuth } from "#storybook/respond.ts";

	const sendButton = (canvas: PlayContext["canvas"]) =>
		canvas.getByRole("button", { name: /send verification/i });

	const fillIn = (canvas: PlayContext["canvas"], address: string) =>
		userEvent.type(canvas.getByLabelText("Email"), address);

	const blank = async ({ canvas }: PlayContext) => {
		await expect(sendButton(canvas)).toBeDisabled();
	};

	const invalid = async ({ canvas }: PlayContext) => {
		await fillIn(canvas, "alice@");
		await expect(sendButton(canvas)).toBeDisabled();
	};

	const valid = async ({ canvas }: PlayContext) => {
		await fillIn(canvas, unverifiedEmail);
		await expect(sendButton(canvas)).toBeEnabled();
	};

	const sending = async ({ canvas }: PlayContext) => {
		await fillIn(canvas, unverifiedEmail);
		await userEvent.click(sendButton(canvas));
		await waitFor(() => expect(sendButton(canvas)).toBeDisabled());
	};

	const sent = async ({ canvas }: PlayContext) => {
		await fillIn(canvas, unverifiedEmail);
		await userEvent.click(sendButton(canvas));
		await expect(await canvas.findByText(/a verification email was sent to/i)).toBeVisible();
		await expect(canvas.getByText(unverifiedEmail)).toBeVisible();
		await expect(canvas.getByRole("link", { name: /back to emails/i })).toBeVisible();
	};

	const sendFailed = async ({ canvas }: PlayContext) => {
		await fillIn(canvas, unverifiedEmail);
		await userEvent.click(sendButton(canvas));
		await expect(await canvas.findByText(/deliberi is down/)).toBeVisible();
	};

	const signedOut = async ({ canvas }: PlayContext) => {
		await fillIn(canvas, unverifiedEmail);
		await userEvent.click(sendButton(canvas));
		await expect(
			await canvas.findByText("You need to be signed in to add an email address.")
		).toBeVisible();
	};

	const { Story } = defineMeta({
		title: "Settings/AddEmailPage",
		component: AddEmailRoute,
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

<Story name="Blank" play={blank} />

<Story name="Invalid address" play={invalid} />

<Story name="Valid address" play={valid} />

<Story name="Sending" play={sending} parameters={{ deliberi: { addEmail: pending } }} />

<Story name="Sent" play={sent} parameters={{ deliberi: { addEmail: ok() } }} />

<Story name="Send failed" play={sendFailed} parameters={{ deliberi: { addEmail: failed(500) } }} />

<Story name="Signed out" play={signedOut} parameters={{ auth: false }} />
