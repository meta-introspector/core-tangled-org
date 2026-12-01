<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import { expect, within } from "storybook/test";
	import { installFetch } from "#storybook/installFetch.ts";
	import { STORYBOOK_BOBBIN_URL } from "#storybook/publicConfig.ts";
	import { clear as clearCache } from "#lib/api/cache.ts";
	import KeysTab from "#lib/components/settings/tabs/KeysTab.svelte";
	import type { PlayContext } from "#storybook/play.ts";
	import SettingsPage from "#storybook/SettingsPage.svelte";

	const record = (rkey: string, name: string, publicKey: string, usages?: string[]) => ({
		uri: `at://did:plc:alice/org.tangled.key.sshKey/${rkey}`,
		value: {
			$type: "org.tangled.key.sshKey",
			name,
			publicKey,
			...(usages ? { usages } : {}),
			createdAt: "2026-11-02T09:00:00.000Z"
		}
	});

	const keys = [
		record(
			"3laptop",
			"Work laptop",
			"ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIHEisipfUi+zRyW1reo72Rt4+EUbM5mKZrI9/PkyHMpR"
		),
		record(
			"3yubikey",
			"YubiKey",
			"ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIOr0s3gZf7W/8vV/EXAMPLEEXAMPLEEXAMPLEEXAMPLE",
			["auth"]
		),
		record(
			"3signer",
			"Commit signing",
			"ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAISIGNINGSIGNINGSIGNINGSIGNINGSIGNINGSIGN",
			["sign"]
		)
	];

	const installBobbin = () => {
		clearCache();
		return installFetch((url) => {
			if (url.origin !== STORYBOOK_BOBBIN_URL) return undefined;
			if (url.pathname.endsWith("org.tangled.publicKey.listKeys"))
				return Response.json({ items: keys });
			return Response.json({ error: "NotFound" }, { status: 404 });
		});
	};

	const rowOf = async (canvas: PlayContext["canvas"], name: string) => {
		const title = await canvas.findByText(name);
		const row = title.closest("div.flex.min-h-2xl");
		if (!(row instanceof HTMLElement)) throw new Error(`no row for ${name}`);
		return within(row);
	};

	const listed = async ({ canvas }: PlayContext) => {
		const laptop = await rowOf(canvas, "Work laptop");
		await expect(laptop.getByText("Authentication")).toBeVisible();
		await expect(laptop.getByText("Signing")).toBeVisible();
		const yubikey = await rowOf(canvas, "YubiKey");
		await expect(yubikey.getByText("Authentication")).toBeVisible();
		await expect(yubikey.queryByText("Signing")).toBeNull();
		const signer = await rowOf(canvas, "Commit signing");
		await expect(signer.queryByText("Authentication")).toBeNull();
		await expect(yubikey.getByRole("link", { name: "Edit" })).toHaveAttribute(
			"href",
			"/settings/keys/3yubikey"
		);
	};

	const { Story } = defineMeta({
		title: "Settings/KeysTab",
		component: KeysTab,
		render: template,
		parameters: {
			layout: "fullscreen",
			auth: true,
			sveltekit_experimental: {
				state: {
					page: {
						url: new URL("http://localhost/settings/keys"),
						data: { publicConfig: { bobbinUrl: STORYBOOK_BOBBIN_URL } }
					}
				}
			}
		},
		beforeEach: installBobbin
	});
</script>

{#snippet template()}
	<SettingsPage><KeysTab /></SettingsPage>
{/snippet}

<Story name="Listed" play={listed} />
