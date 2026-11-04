<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import { expect, fn, userEvent, waitFor } from "storybook/test";
	import ChangeHandleRoute from "#routes/settings/profile/handle/+page.svelte";
	import oauthMetadata from "#lib/oauth-client-metadata.ts";
	import { installFetch } from "#storybook/installFetch.ts";
	import type { PlayContext } from "#storybook/play.ts";

	const updates = fn();

	const pds =
		(update: () => Response, domain = ".tngl.sh") =>
		(pathname: string, init: RequestInit): Response => {
			if (pathname.includes("com.atproto.server.describeServer"))
				return Response.json({
					did: "did:web:pds.example.test",
					availableUserDomains: [domain]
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

	// carol.tngl.sh belongs to someone else, everything else is free
	const resolveHandles = () =>
		installFetch((url) => {
			if (url.pathname !== "/xrpc/blue.microcosm.identity.resolveMiniDoc") return undefined;
			const identifier = url.searchParams.get("identifier");
			return identifier === "carol.tngl.sh"
				? Response.json({
						did: "did:plc:carol",
						handle: identifier,
						pds: "https://pds.test"
					})
				: Response.json({ error: "NotFound" }, { status: 404 });
		});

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

	const refusesHandleOfAnotherAccount = async ({ canvas }: PlayContext) => {
		updates.mockClear();
		await canvas.findByText(".tngl.sh");
		await userEvent.type(canvas.getByLabelText("Handle"), "carol");
		await userEvent.click(saveButton(canvas));
		await expect(
			await canvas.findByText("This handle is taken. Choose another one.")
		).toBeVisible();
		await expect(updates).not.toHaveBeenCalled();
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
		tags: ["autodocs"],
		parameters: { auth: { respond: pds(accepted) } },
		beforeEach: resolveHandles
	});
</script>

<Story name="Pick a new subdomain" play={savesSubdomain} />

<Story
	name="Domain listed without a dot"
	play={savesSubdomain}
	parameters={{ auth: { respond: pds(accepted, "tngl.sh") } }}
/>

<Story name="Handle taken" play={reportsTaken} parameters={{ auth: { respond: pds(taken) } }} />

<Story name="Handle of another account" play={refusesHandleOfAnotherAccount} />

<Story name="Own domain" play={explainsOwnDomain} />

<Story
	name="Signed in before handle changes"
	play={asksToSignInAgain}
	parameters={{ auth: { scope: olderScope } }}
/>
