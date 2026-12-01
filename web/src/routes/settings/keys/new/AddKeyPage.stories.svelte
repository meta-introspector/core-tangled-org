<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import { expect, userEvent } from "storybook/test";
	import AddKeyRoute from "#routes/settings/keys/new/+page.svelte";
	import type { PlayContext } from "#storybook/play.ts";
	import SettingsPage from "#storybook/SettingsPage.svelte";
	import { STORYBOOK_BOBBIN_URL as SETTINGS_BOBBIN_URL } from "#storybook/publicConfig.ts";

	const fillIn = async ({ canvas }: PlayContext) => {
		await userEvent.type(canvas.getByLabelText("Title"), "YubiKey");
		await userEvent.type(
			canvas.getByLabelText("Key"),
			"ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIHEisipfUi+zRyW1reo72Rt4+EUbM5mKZrI9/PkyHMpR"
		);
	};

	const defaults = async (context: PlayContext) => {
		await fillIn(context);
		const { canvas } = context;
		await expect(canvas.getByRole("checkbox", { name: /authentication/i })).toBeChecked();
		await expect(canvas.getByRole("checkbox", { name: /signing/i })).toBeChecked();
		await expect(canvas.getByRole("button", { name: "Add" })).toBeEnabled();
	};

	const authOnly = async (context: PlayContext) => {
		await fillIn(context);
		await userEvent.click(context.canvas.getByRole("checkbox", { name: /signing/i }));
		await expect(context.canvas.getByRole("button", { name: "Add" })).toBeEnabled();
	};

	const noneSelected = async (context: PlayContext) => {
		await fillIn(context);
		const { canvas } = context;
		await userEvent.click(canvas.getByRole("checkbox", { name: /authentication/i }));
		await userEvent.click(canvas.getByRole("checkbox", { name: /signing/i }));
		await expect(canvas.getByText(/pick at least one use/i)).toBeVisible();
		await expect(canvas.getByRole("button", { name: "Add" })).toBeDisabled();
	};

	const { Story } = defineMeta({
		title: "Settings/AddKeyPage",
		component: AddKeyRoute,
		render: template,
		parameters: {
			layout: "fullscreen",
			auth: true,
			sveltekit_experimental: {
				state: {
					page: {
						url: new URL("http://localhost/settings/keys/new"),
						data: { publicConfig: { bobbinUrl: SETTINGS_BOBBIN_URL } }
					}
				}
			}
		}
	});
</script>

{#snippet template()}
	<SettingsPage><AddKeyRoute /></SettingsPage>
{/snippet}

<Story name="Both uses" play={defaults} />

<Story name="Authentication only" play={authOnly} />

<Story name="No use selected" play={noneSelected} />
