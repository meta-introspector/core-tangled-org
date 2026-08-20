<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import VouchButton from "./VouchButton.svelte";

	// distinct dids per story keep the derived popover ids unique on the autodocs
	// page (several triggers render there at once). none match the mock user's did
	// (did:plc:alice), so the button always shows — except the "Self" story.
	const { Story } = defineMeta({
		title: "Profile/VouchButton",
		component: VouchButton,
		tags: ["autodocs"],
		argTypes: {
			profileLabel: { control: "text" },
			bordered: { control: "boolean" },
			insetShadow: { control: "boolean" }
		},
		args: {
			profileDid: "did:plc:3p7ejjxnufohsygt5vbyxb2i",
			profileLabel: "joshka.net",
			bordered: true,
			insetShadow: true
		}
	});
</script>

<!-- signed in, no existing vouch: neutral trigger, popover opens on "None" -->
<Story name="Undecided" parameters={{ auth: true }}>
	{#snippet template(args)}
		<div class="w-64">
			<VouchButton {...args} initialVouch={null} />
		</div>
	{/snippet}
</Story>

<!-- viewer has vouched: success trigger, popover preselects "Vouch" + reason -->
<Story name="Vouched" parameters={{ auth: true }}>
	{#snippet template(args)}
		<div class="w-64">
			<VouchButton
				{...args}
				profileDid="did:plc:vouched000000000000000"
				initialVouch={{
					kind: "vouch",
					reason: "Reviewed a tricky PR with care and patience."
				}}
			/>
		</div>
	{/snippet}
</Story>

<!-- viewer has denounced: danger trigger, popover preselects "Denounce" -->
<Story name="Denounced" parameters={{ auth: true }}>
	{#snippet template(args)}
		<div class="w-64">
			<VouchButton
				{...args}
				profileDid="did:plc:denounced0000000000000"
				initialVouch={{ kind: "denounce" }}
			/>
		</div>
	{/snippet}
</Story>

<!-- the appearance matrix: bordered vs borderless (both raised), across all three
	 vouch states. tweak the `bordered`/`insetShadow` controls to compare. -->
<Story name="Appearance variants" parameters={{ auth: true }}>
	{#snippet template(args)}
		<div class="grid grid-cols-2 gap-4">
			{#each [{ label: "Bordered", bordered: true, insetShadow: true }, { label: "Borderless", bordered: false, insetShadow: true }] as look (look.label)}
				<div class="space-y-3">
					<p class="typography-paragraph-small text-foreground-subtle">{look.label}</p>
					<VouchButton
						{...args}
						profileDid={`did:plc:variant-none-${look.label}`}
						bordered={look.bordered}
						insetShadow={look.insetShadow}
						initialVouch={null}
					/>
					<VouchButton
						{...args}
						profileDid={`did:plc:variant-vouch-${look.label}`}
						bordered={look.bordered}
						insetShadow={look.insetShadow}
						initialVouch={{ kind: "vouch" }}
					/>
					<VouchButton
						{...args}
						profileDid={`did:plc:variant-denounce-${look.label}`}
						bordered={look.bordered}
						insetShadow={look.insetShadow}
						initialVouch={{ kind: "denounce" }}
					/>
				</div>
			{/each}
		</div>
	{/snippet}
</Story>

<!-- borderless ghost trigger: no outline, state carried by icon + label color -->
<Story name="Borderless" args={{ bordered: false }} parameters={{ auth: true }}>
	{#snippet template(args)}
		<div class="w-64">
			<VouchButton {...args} profileDid="did:plc:borderless00000000000" initialVouch={null} />
		</div>
	{/snippet}
</Story>

<!-- flat trigger, opting out of the default inset shadow -->
<Story name="Without shadow" args={{ insetShadow: false }} parameters={{ auth: true }}>
	{#snippet template(args)}
		<div class="w-64">
			<VouchButton
				{...args}
				profileDid="did:plc:shadow0000000000000000"
				initialVouch={null}
			/>
		</div>
	{/snippet}
</Story>

<!-- submitting hits the mock agent's rejecting fetch, so the popover shows the
	 error state after pressing Save -->
<Story name="Submission fails" parameters={{ auth: true }}>
	{#snippet template(args)}
		<div class="w-64">
			<VouchButton {...args} profileDid="did:plc:failure00000000000000" initialVouch={null} />
		</div>
	{/snippet}
</Story>

<!-- signed out: falls back to a login call-to-action -->
<Story name="Signed out" parameters={{ auth: false }}>
	{#snippet template(args)}
		<div class="w-64">
			<VouchButton {...args} initialVouch={null} />
		</div>
	{/snippet}
</Story>

<!-- viewing your own profile: the button is hidden entirely (renders nothing) -->
<Story name="Self (hidden)" parameters={{ auth: true }}>
	{#snippet template(args)}
		<div class="w-64">
			<VouchButton {...args} profileDid="did:plc:alice" initialVouch={null} />
			<p class="typography-paragraph-small text-foreground-subtle">
				Nothing renders above — you can't vouch for yourself.
			</p>
		</div>
	{/snippet}
</Story>
