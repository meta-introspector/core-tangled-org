<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import MockAuthProvider from "$lib/components/testing/MockAuthProvider.svelte";
	import VouchButton from "./VouchButton.svelte";

	// each story uses a different did. this keeps the derived popover ids different on
	// the autodocs page, where several triggers render at the same time. none of the dids
	// match the mock user's did (did:plc:alice), so the button always shows, except in
	// the "Self" story.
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

<!-- signed in, with no vouch. the trigger is neutral, and the popover opens with "None" selected. -->
<Story name="Undecided">
	{#snippet template(args)}
		<MockAuthProvider>
			<div class="w-64">
				<VouchButton {...args} initialVouch={null} />
			</div>
		</MockAuthProvider>
	{/snippet}
</Story>

<!-- the trigger shows success, and the popover opens with "Vouch" selected and shows the existing reason -->
<Story name="Vouched">
	{#snippet template(args)}
		<MockAuthProvider>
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
		</MockAuthProvider>
	{/snippet}
</Story>

<!-- the trigger shows danger, and the popover opens with "Denounce" selected -->
<Story name="Denounced">
	{#snippet template(args)}
		<MockAuthProvider>
			<div class="w-64">
				<VouchButton
					{...args}
					profileDid="did:plc:denounced0000000000000"
					initialVouch={{ kind: "denounce" }}
				/>
			</div>
		</MockAuthProvider>
	{/snippet}
</Story>

<!-- the appearance grid: bordered and borderless triggers, the two of them raised, across all three
	 vouch states. adjust the `bordered` and `insetShadow` controls to compare them. -->
<Story name="Appearance variants">
	{#snippet template(args)}
		<MockAuthProvider>
			<div class="grid grid-cols-2 gap-4">
				{#each [{ label: "Bordered", bordered: true, insetShadow: true }, { label: "Borderless", bordered: false, insetShadow: true }] as look (look.label)}
					<div class="space-y-3">
						<p class="typography-paragraph-small text-foreground-subtle">
							{look.label}
						</p>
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
		</MockAuthProvider>
	{/snippet}
</Story>

<!-- a borderless ghost trigger, with no outline. the icon and label color show the state. -->
<Story name="Borderless" args={{ bordered: false }}>
	{#snippet template(args)}
		<MockAuthProvider>
			<div class="w-64">
				<VouchButton
					{...args}
					profileDid="did:plc:borderless00000000000"
					initialVouch={null}
				/>
			</div>
		</MockAuthProvider>
	{/snippet}
</Story>

<!-- a flat trigger, without the default inset shadow -->
<Story name="Without shadow" args={{ insetShadow: false }}>
	{#snippet template(args)}
		<MockAuthProvider>
			<div class="w-64">
				<VouchButton
					{...args}
					profileDid="did:plc:shadow0000000000000000"
					initialVouch={null}
				/>
			</div>
		</MockAuthProvider>
	{/snippet}
</Story>

<!-- the mock agent's fetch always fails. after the user presses Save, the popover
	 shows the error state. -->
<Story name="Submission fails">
	{#snippet template(args)}
		<MockAuthProvider>
			<div class="w-64">
				<VouchButton
					{...args}
					profileDid="did:plc:failure00000000000000"
					initialVouch={null}
				/>
			</div>
		</MockAuthProvider>
	{/snippet}
</Story>

<!-- signed out: the button becomes a login link -->
<Story name="Signed out">
	{#snippet template(args)}
		<MockAuthProvider signedIn={false}>
			<div class="w-64">
				<VouchButton {...args} initialVouch={null} />
			</div>
		</MockAuthProvider>
	{/snippet}
</Story>

<!-- for the viewer's own profile, the button is fully hidden and renders nothing -->
<Story name="Self (hidden)">
	{#snippet template(args)}
		<MockAuthProvider>
			<div class="w-64">
				<VouchButton {...args} profileDid="did:plc:alice" initialVouch={null} />
				<p class="typography-paragraph-small text-foreground-subtle">
					Nothing renders above — you can't vouch for yourself.
				</p>
			</div>
		</MockAuthProvider>
	{/snippet}
</Story>
