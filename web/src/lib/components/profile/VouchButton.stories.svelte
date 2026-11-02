<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import type { ComponentProps } from "svelte";
	import { expect, screen, userEvent, waitFor } from "storybook/test";
	import VouchButton from "#lib/components/profile/VouchButton.svelte";
	import type { PlayContext } from "#storybook/play.ts";
	import { hang } from "#storybook/respond.ts";

	const openAndSave = async (canvas: PlayContext["canvas"]) => {
		const trigger = await canvas.findByRole("button", { name: "Vouch" });
		await userEvent.click(trigger);
		const choices = await screen.findAllByRole("button", { name: "Vouch" });
		const vouchChoice = choices.find((button) => button.closest("dialog"));
		if (!vouchChoice) throw new Error("vouch choice not found in modal");
		await userEvent.click(vouchChoice);
		const save = await screen.findByRole("button", { name: "Save" });
		await userEvent.click(save);
		return save;
	};

	// saving: the Save button swaps its check icon for a spinner while the write
	// is in flight
	const saving = async ({ canvas }: PlayContext) => {
		const save = await openAndSave(canvas);
		await waitFor(() => expect(save).toHaveAttribute("aria-busy", "true"));
		await expect(save).toBeDisabled();
	};

	// the save failed: the modal shows the error via the Error component
	const saveError = async ({ canvas }: PlayContext) => {
		await openAndSave(canvas);
		await waitFor(() =>
			expect(screen.getByRole("alert")).toHaveTextContent("network request failed")
		);
		await expect(screen.getByRole("button", { name: "Save" })).toHaveAttribute(
			"data-variant",
			"primary"
		);
	};

	const signedOutCta = async ({ canvas }: PlayContext) => {
		const link = await canvas.findByRole("link", { name: "Vouch" });
		expect(link.getAttribute("href")).toContain("/login");
	};

	// none of the per-story dids match the mock user's did (did:plc:alice), so the
	// button always shows — except the "Self" story.
	const { Story } = defineMeta({
		title: "Profile/VouchButton",
		component: VouchButton,
		tags: ["autodocs"],
		render: template,
		argTypes: {
			profileLabel: { control: "text" },
			bordered: { control: "boolean" }
		},
		args: {
			profileDid: "did:plc:3p7ejjxnufohsygt5vbyxb2i",
			profileLabel: "erin.tngl.sh",
			bordered: true
		},
		parameters: { auth: true }
	});
</script>

{#snippet template(args: ComponentProps<typeof VouchButton>)}
	<div class="w-64">
		<VouchButton {...args} />
	</div>
{/snippet}

<Story name="Undecided" />

<Story
	name="Vouched"
	args={{
		profileDid: "did:plc:vouched000000000000000",
		initialVouch: {
			kind: "vouch",
			reason: "Reviewed a tricky PR with care and patience."
		}
	}}
/>

<Story
	name="Denounced"
	args={{ profileDid: "did:plc:denounced0000000000000", initialVouch: { kind: "denounce" } }}
/>

<!-- the appearance matrix: bordered vs borderless, across all three
	 vouch states. tweak the `bordered` control to compare. -->
<Story name="Appearance variants">
	{#snippet template(args)}
		<div class="grid grid-cols-2 gap-md">
			{#each [{ label: "Bordered", bordered: true }, { label: "Borderless", bordered: false }] as look (look.label)}
				<div class="space-y-sm">
					<p class="typography-paragraph-small text-foreground-subtle">{look.label}</p>
					<VouchButton
						{...args}
						profileDid={`did:plc:variant-none-${look.label}`}
						bordered={look.bordered}
					/>
					<VouchButton
						{...args}
						profileDid={`did:plc:variant-vouch-${look.label}`}
						bordered={look.bordered}
						initialVouch={{ kind: "vouch" }}
					/>
					<VouchButton
						{...args}
						profileDid={`did:plc:variant-denounce-${look.label}`}
						bordered={look.bordered}
						initialVouch={{ kind: "denounce" }}
					/>
				</div>
			{/each}
		</div>
	{/snippet}
</Story>

<!-- a hung write: the Save button's icon swaps to a spinner while the save is in flight -->
<Story
	name="Saving"
	args={{ profileDid: "did:plc:saving000000000000000" }}
	play={saving}
	parameters={{ auth: { respond: hang } }}
/>

<!-- the save failed: the modal shows the error through the Error component -->
<Story name="Save error" args={{ profileDid: "did:plc:savefail0000000000000" }} play={saveError} />

<!-- signed out: falls back to a login call-to-action -->
<Story name="Signed out" play={signedOutCta} parameters={{ auth: false }} />

<!-- viewing your own profile: the button is hidden entirely (renders nothing) -->
<Story name="Self (hidden)">
	{#snippet template(args)}
		<div class="w-64">
			<VouchButton {...args} profileDid="did:plc:alice" />
			<p class="typography-paragraph-small text-foreground-subtle">
				Nothing renders above — you can't vouch for yourself.
			</p>
		</div>
	{/snippet}
</Story>
