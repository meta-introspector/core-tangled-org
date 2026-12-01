<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import { expect, userEvent, waitFor } from "storybook/test";
	import { installFetch } from "#storybook/installFetch.ts";
	import { STORYBOOK_BOBBIN_URL } from "#storybook/publicConfig.ts";
	import EditKeyRoute from "#routes/settings/keys/[rkey]/+page.svelte";
	import type { PlayContext } from "#storybook/play.ts";
	import SettingsPage from "#storybook/SettingsPage.svelte";

	const yubikey = {
		uri: "at://did:plc:alice/org.tangled.key.sshKey/3yubikey",
		cid: "bafyreibfko5xzzdptcimcaql4tmsaffgr6jhreyjz3tv6nlh34si6k4u7e",
		value: {
			$type: "org.tangled.key.sshKey",
			name: "YubiKey",
			publicKey:
				"ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIOr0s3gZf7W/8vV/EXAMPLEEXAMPLEEXAMPLEEXAMPLE",
			usages: ["auth"],
			createdAt: "2026-11-02T09:00:00.000Z"
		}
	};

	let written: Record<string, unknown> | null = null;

	const pds = (pathname: string, init: RequestInit) => {
		if (pathname.includes("getRecord")) return Response.json(yubikey);
		if (pathname.includes("putRecord")) {
			written = JSON.parse(String(init.body));
			return Response.json({
				uri: yubikey.uri,
				cid: "bafyreibfko5xzzdptcimcaql4tmsaffgr6jhreyjz3tv6nlh34si6k4u7f"
			});
		}
		return new Response(null, { status: 404 });
	};

	const installBobbin = () => {
		written = null;
		return installFetch((url) =>
			url.origin === STORYBOOK_BOBBIN_URL &&
			url.pathname.endsWith("org.tangled.bobbin.awaitRecord")
				? Response.json({ status: "indexed" })
				: undefined
		);
	};

	const checkbox = (canvas: PlayContext["canvas"], name: RegExp) =>
		canvas.findByRole("checkbox", { name });

	const current = async ({ canvas }: PlayContext) => {
		await expect(await canvas.findByText("Edit YubiKey")).toBeVisible();
		await expect(await checkbox(canvas, /authentication/i)).toBeChecked();
		await expect(await checkbox(canvas, /signing/i)).not.toBeChecked();
		await expect(canvas.getByRole("button", { name: "Save" })).toBeEnabled();
	};

	const noneSelected = async ({ canvas }: PlayContext) => {
		await userEvent.click(await checkbox(canvas, /authentication/i));
		await expect(canvas.getByText(/pick at least one use/i)).toBeVisible();
		await expect(canvas.getByRole("button", { name: "Save" })).toBeDisabled();
	};

	const saved = async ({ canvas }: PlayContext) => {
		await userEvent.click(await checkbox(canvas, /signing/i));
		await userEvent.click(canvas.getByRole("button", { name: "Save" }));
		await waitFor(() => expect(written).not.toBeNull());
		await expect(written).toMatchObject({
			swapRecord: yubikey.cid,
			record: { name: "YubiKey", publicKey: yubikey.value.publicKey }
		});
		await expect((written?.record as Record<string, unknown>).usages).toBeUndefined();
	};

	const { Story } = defineMeta({
		title: "Settings/EditKeyPage",
		component: EditKeyRoute,
		render: template,
		parameters: {
			layout: "fullscreen",
			auth: { respond: pds },
			sveltekit_experimental: {
				state: {
					page: {
						url: new URL("http://localhost/settings/keys/3yubikey"),
						params: { rkey: "3yubikey" },
						data: { publicConfig: { bobbinUrl: STORYBOOK_BOBBIN_URL } }
					}
				}
			}
		},
		beforeEach: installBobbin
	});
</script>

{#snippet template()}
	<SettingsPage><EditKeyRoute /></SettingsPage>
{/snippet}

<Story name="Current usages" play={current} />

<Story name="No use selected" play={noneSelected} />

<Story name="Both uses saved" play={saved} />
