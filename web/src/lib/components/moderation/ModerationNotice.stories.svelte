<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import { expect, userEvent, within } from "storybook/test";
	import type { CanonicalResourceUri, Did } from "@atcute/lexicons/syntax";
	import type { Moderation } from "#lib/api/moderationLabels.ts";
	import type { HiddenContentSize } from "#lib/components/ui/HiddenContent.svelte";
	import ModerationNotice from "#lib/components/moderation/ModerationNotice.svelte";
	import { createModerationGate } from "#lib/components/moderation/gate.svelte.ts";

	const account: Did = "did:plc:flagged";
	const comment: CanonicalResourceUri = "at://did:plc:repo/org.tangled.feed.comment/3comment";
	const issue: CanonicalResourceUri = "at://did:plc:repo/org.tangled.track.ticket/3issue";

	const { Story } = defineMeta({ title: "Moderation/ModerationNotice" });
</script>

{#snippet notice(moderation: Moderation, size?: HiddenContentSize)}
	{@const gate = createModerationGate(() => moderation)}
	<ModerationNotice {gate} {size} />
{/snippet}

<Story name="Flagged account" asChild>
	{@render notice({ level: "warn", target: account })}
</Story>
<Story name="Hidden account" asChild>
	{@render notice({ level: "hide", target: account })}
</Story>
<Story name="Flagged comment" asChild>
	{@render notice({ level: "warn", target: comment })}
</Story>
<Story name="Hidden issue" asChild>
	{@render notice({ level: "hide", target: issue }, "regular")}
</Story>

<Story
	name="Revealed"
	asChild
	play={async ({ canvasElement }) => {
		const canvas = within(canvasElement);
		await userEvent.click(canvas.getByRole("button", { name: "Show anyway" }));
		await expect(canvas.queryByText("This issue has been flagged.")).toBeNull();
	}}
>
	{@render notice({ level: "warn", target: issue })}
</Story>
