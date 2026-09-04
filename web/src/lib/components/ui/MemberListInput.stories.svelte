<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import MemberListInput from "$lib/components/ui/MemberListInput.svelte";
	import type { InputTag } from "$lib/components/ui/inputField";

	// live typeahead calls searchActorsTypeahead against a real bobbin — with
	// no server behind this url, only the tags below render; typing won't
	// surface suggestions in Storybook the way it would against a live app.
	const { Story } = defineMeta({
		title: "UI/MemberListInput",
		component: MemberListInput,
		tags: ["autodocs"],
		args: {
			bobbinUrl: "https://bobbin.tngl.boltless.dev"
		}
	});
</script>

<script lang="ts">
	let empty = $state<InputTag[]>([]);
	let withMembers = $state<InputTag[]>([
		{ value: "eti.tf", field: "did:plc:eti" },
		{ value: "oppi.li", field: "did:plc:oppi" }
	]);
</script>

<Story name="Empty" asChild>
	<div class="max-w-md">
		<MemberListInput bobbinUrl="https://bobbin.tngl.boltless.dev" bind:tags={empty} />
	</div>
</Story>

<Story name="With members" asChild>
	<div class="max-w-md">
		<MemberListInput bobbinUrl="https://bobbin.tngl.boltless.dev" bind:tags={withMembers} />
	</div>
</Story>
