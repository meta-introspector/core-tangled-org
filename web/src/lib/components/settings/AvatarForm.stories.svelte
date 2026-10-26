<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import { expect, fn, userEvent, waitFor, within } from "storybook/test";
	import AvatarForm from "#lib/components/settings/AvatarForm.svelte";

	const confirmsRemoval = async ({
		canvas,
		args
	}: {
		canvas: ReturnType<typeof within>;
		args: { onsave: (image: File | null) => Promise<void> };
	}) => {
		await userEvent.click(canvas.getByRole("button", { name: "Remove avatar" }));
		const dialog = within(document.body).getByRole("dialog");
		await waitFor(() => expect(dialog).toBeVisible());
		await expect(args.onsave).not.toHaveBeenCalled();
		await userEvent.click(within(dialog).getByRole("button", { name: "Remove" }));
		await waitFor(() => expect(args.onsave).toHaveBeenCalledWith(null));
	};

	const { Story } = defineMeta({
		title: "Settings/AvatarForm",
		component: AvatarForm,
		tags: ["autodocs"],
		args: {
			backHref: "/settings",
			did: "did:plc:alice",
			handle: "alice.tngl.sh",
			hasAvatar: true,
			onsave: fn(async () => {})
		}
	});
</script>

<Story name="With avatar" play={confirmsRemoval} />

<Story name="Without avatar" args={{ hasAvatar: false }} />
