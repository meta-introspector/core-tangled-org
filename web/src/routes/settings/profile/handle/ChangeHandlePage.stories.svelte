<script module lang="ts">
	import { defineMeta, type StoryContext } from "@storybook/addon-svelte-csf";
	import { expect, fn, userEvent, waitFor } from "storybook/test";
	import ChangeHandleRoute from "./+page.svelte";
	import oauthMetadata from "#lib/oauth-client-metadata.ts";

	type PlayContext = Pick<StoryContext<Record<string, unknown>>, "canvas">;

	const updates = fn();

	const pds =
		(update: () => Response) =>
		(pathname: string, init: RequestInit): Response => {
			if (pathname.includes("com.atproto.server.describeServer"))
				return Response.json({
					did: "did:web:pds.example.test",
					availableUserDomains: [".tngl.sh"]
				});
			if (pathname.includes("com.atproto.identity.updateHandle")) {
				updates(JSON.parse(String(init.body)));
				return update();
			}
			return Response.json({ error: "NotFound" }, { status: 404 });
		};

	const accepted = () => new Response(null, { status: 200 });
	const taken = () =>
		Response.json(
			{ error: "HandleNotAvailable", message: "Handle already taken" },
			{ status: 400 }
		);

	const saveButton = (canvas: PlayContext["canvas"]) =>
		canvas.getByRole("button", { name: "Save" });

	const savesSubdomain = async ({ canvas }: PlayContext) => {
		updates.mockClear();
		await expect(await canvas.findByText(".tngl.sh")).toBeVisible();
		const input = canvas.getByLabelText("Handle");
		await expect(saveButton(canvas)).toBeDisabled();
		await userEvent.type(input, "Alice-New");
		await expect(saveButton(canvas)).toBeEnabled();
		await userEvent.click(saveButton(canvas));
		await waitFor(() => expect(updates).toHaveBeenCalledWith({ handle: "alice-new.tngl.sh" }));
	};

	const reportsTaken = async ({ canvas }: PlayContext) => {
		await canvas.findByText(".tngl.sh");
		await userEvent.type(canvas.getByLabelText("Handle"), "bob");
		await userEvent.click(saveButton(canvas));
		await expect(
			await canvas.findByText("This handle is taken. Choose another one.")
		).toBeVisible();
	};

	const explainsOwnDomain = async ({ canvas }: PlayContext) => {
		await userEvent.click(await canvas.findByRole("switch", { name: "I have my own domain" }));
		await userEvent.type(canvas.getByLabelText("Handle"), "example.com");
		await expect(await canvas.findByText("_atproto.example.com")).toBeVisible();
		await expect(canvas.getByText("did=did:plc:alice")).toBeVisible();
		await expect(saveButton(canvas)).toBeDisabled();
	};

	const asksToSignInAgain = async ({ canvas }: PlayContext) => {
		await expect(await canvas.findByRole("button", { name: "Sign in again" })).toBeVisible();
		await expect(canvas.queryByLabelText("Handle")).toBeNull();
	};

	const olderScope = oauthMetadata.scope
		.split(" ")
		.filter((scope) => scope !== "identity:handle")
		.join(" ");

	const { Story } = defineMeta({
		title: "Settings/ChangeHandlePage",
		component: ChangeHandleRoute,
		tags: ["autodocs"]
	});
</script>

<Story
	name="Pick a new subdomain"
	play={savesSubdomain}
	parameters={{ auth: { respond: pds(accepted) } }}
/>

<Story name="Handle taken" play={reportsTaken} parameters={{ auth: { respond: pds(taken) } }} />

<Story
	name="Own domain"
	play={explainsOwnDomain}
	parameters={{ auth: { respond: pds(accepted) } }}
/>

<Story
	name="Signed in before handle changes"
	play={asksToSignInAgain}
	parameters={{ auth: { respond: pds(accepted), scope: olderScope } }}
/>
