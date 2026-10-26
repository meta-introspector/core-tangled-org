<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import VouchAvatar from "#lib/components/profile/VouchAvatar.svelte";
	import VouchArrivalReplay from "#storybook/VouchArrivalReplay.svelte";
	import type { NetworkVouchItem, VouchKind } from "#lib/api/graph.ts";

	const viewer = "did:plc:alice";
	const actor = "did:plc:subject";
	const item = (author: string, kind: VouchKind): NetworkVouchItem => ({
		actor,
		uri: `at://${author}/org.tangled.graph.vouch/${actor}`,
		value: {
			$type: "org.tangled.graph.vouch",
			kind,
			createdAt: "2026-01-01T00:00:00.000Z"
		}
	});
	const previews = {
		directVouch: [item(viewer, "vouch")],
		directDenounce: [item(viewer, "denounce")],
		mixed: [item("did:plc:friend", "vouch"), item("did:plc:critic", "denounce")],
		indirectVouch: [item("did:plc:friend", "vouch")],
		indirectDenounce: [item("did:plc:critic", "denounce")],
		none: []
	} satisfies Record<string, NetworkVouchItem[]>;

	const { Story } = defineMeta({
		title: "Profile/VouchAvatar",
		component: VouchAvatar,
		tags: ["autodocs"],
		args: { did: actor, handle: "subject.tngl.sh", size: "full", class: "size-16" }
	});
</script>

<Story name="Direct vouch" args={{ preview: previews.directVouch }} parameters={{ auth: true }} />
<Story
	name="Direct denounce"
	args={{ preview: previews.directDenounce }}
	parameters={{ auth: true }}
/>
<Story name="Mixed" args={{ preview: previews.mixed }} parameters={{ auth: true }} />
<Story
	name="Indirect vouch"
	args={{ preview: previews.indirectVouch }}
	parameters={{ auth: true }}
/>
<Story
	name="Indirect denounce"
	args={{ preview: previews.indirectDenounce }}
	parameters={{ auth: true }}
/>
<Story name="None" args={{ preview: previews.none }} parameters={{ auth: true }} />
<Story name="Arrival" parameters={{ auth: true }}>
	{#snippet template(args)}
		<div class="flex flex-wrap items-start gap-lg font-sans typography-paragraph-small">
			{#each Object.entries(previews) as [name, vouches] (name)}
				<div class="flex flex-col items-center gap-xs text-foreground-muted">
					<VouchArrivalReplay {vouches}>
						{#snippet children({ preview })}
							<VouchAvatar {...args} {preview} />
						{/snippet}
					</VouchArrivalReplay>
					<span>{name}</span>
				</div>
			{/each}
		</div>
	{/snippet}
</Story>
